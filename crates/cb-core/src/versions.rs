//! What the app knows of an essay's file, so that it never writes over what another program wrote there, and the versions
//! it keeps of an essay without being asked.
//!
//! Every caller holds `Core::doc_files`, so nothing of ours comes between looking at a file and writing it.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use cb_api::CoreError;
use cb_types::{DocId, FileText, RecoveryChoice, SaveReason, kept};

use crate::api::{Ce as _, Core, LOSSY};

/// How long someone writes before a version is kept.
const EVERY: Duration = Duration::from_secs(20 * 60);

/// What the app knows of an essay that was opened.
#[derive(Debug, Default)]
pub(crate) struct Known {
    /// An editor has it. What is known of a closed essay is only the text it had.
    open: bool,
    /// The text of the file as it was last read for the editor, or written.
    hash: u64,
    /// That text, until the first change is written over it.
    opened: Option<String>,
    /// Text from before a crash that nobody has chosen about yet. The journal holds it too, until something is written.
    unsaved: Option<String>,
    /// The text Common wrote last, which is the version to keep when the essay is closed.
    last: Option<String>,
    /// When a version was last kept, once something was changed.
    kept_at: Option<Instant>,
    /// What another program wrote, once it and the text here were kept as versions.
    asked: Option<u64>,
    /// The text the editor took over from another program.
    taken: Option<u64>,
}

pub(crate) type KnownFiles = Mutex<HashMap<DocId, Known>>;

/// The same for texts that differ only in line endings or a byte order mark.
fn hash(text: &str) -> u64 {
    cb_docs::content_hash(text.trim_start_matches('\u{FEFF}').replace('\r', "").as_bytes())
}

fn with<T>(c: &Core, f: impl FnOnce(&mut HashMap<DocId, Known>) -> T) -> T {
    f(&mut c.known_files.lock().unwrap_or_else(PoisonError::into_inner))
}

/// An editor is about to ask for the text of this essay: what is known of it starts again with that.
pub(crate) fn forget(c: &Core, doc: DocId) {
    with(c, |all| all.remove(&doc));
}

/// The file was read for the editor. `unsaved` is the text from before a crash. An essay that is open already keeps what
/// is known of it: its editor did not get this text.
pub(crate) fn opened(c: &Core, doc: DocId, text: &str, unsaved: Option<String>) {
    with(c, |all| {
        if all.get(&doc).is_none_or(|k| !k.open) {
            let known = Known { open: true, hash: hash(text), opened: Some(text.to_owned()), unsaved, ..Known::default() };
            all.insert(doc, known);
        }
    });
}

/// Whether an editor has this essay.
pub(crate) fn is_open(c: &Core, doc: DocId) -> bool {
    with(c, |all| all.get(&doc).is_some_and(|k| k.open))
}

/// Whether `text`, which the file has now, is something the app neither read for the editor nor wrote.
fn is_new(c: &Core, doc: DocId, text: &str) -> bool {
    with(c, |all| all.get(&doc).is_some_and(|k| k.hash != hash(text)))
}

/// Keeps `text` as a version unless the last one has it. Says whether it was added.
pub(crate) async fn keep(c: &Core, doc: DocId, text: String, why: &str) -> Result<bool, CoreError> {
    let added = c.store.docs().keep_version(doc, text, why.to_owned()).await.ce("Could not keep a version")?;
    with(c, |all| {
        if let Some(at) = all.get_mut(&doc).and_then(|k| k.kept_at.as_mut()) {
            *at = Instant::now();
        }
    });
    Ok(added.is_some())
}

/// The same for a version that must not get in the way of saving.
async fn keep_if_possible(c: &Core, doc: DocId, text: String, why: &str) -> bool {
    keep(c, doc, text, why).await.unwrap_or_else(|e| {
        tracing::warn!(%e, why, "a version of an essay could not be kept");
        false
    })
}

/// Text that could not be written to the essay's file waits here.
async fn to_journal(c: &Core, doc: DocId, path: &Path, text: &str) {
    free_the_journal(c, doc, text).await;
    if with(c, |all| all.get(&doc).is_some_and(|k| k.unsaved.is_some())) {
        return;
    }
    if let Err(e) = c.journal.write(doc, path, text) {
        tracing::warn!(%e, "unsaved text could not be put in the recovery journal");
    }
}

/// Makes the text from before a crash a version, when nobody chose about it before something else is saved: the journal
/// has room for one text. It stays there as long as it is nowhere else.
async fn free_the_journal(c: &Core, doc: DocId, next: &str) {
    let Some(left) = with(c, |all| all.get_mut(&doc).and_then(|k| k.unsaved.take())) else { return };
    if left != next
        && let Err(e) = keep(c, doc, left.clone(), kept::UNSAVED).await
    {
        tracing::warn!(%e, "recovered text could not be kept as a version");
        with(c, |all| all.entry(doc).or_default().unsaved = Some(left));
    }
}

fn clear_journal(c: &Core, doc: DocId) {
    if !with(c, |all| all.get(&doc).is_some_and(|k| k.unsaved.is_some())) {
        let _ = c.journal.clear(doc);
    }
}

/// Looks at the file before `text` is written there, and keeps what must not go: what another program wrote is an error,
/// and stays. Says whether there is anything to write.
pub(crate) async fn before_writing(
    c: &Core,
    doc: DocId,
    path: &Path,
    text: &str,
    reason: SaveReason,
) -> Result<bool, CoreError> {
    let (theirs, lossy) = match c.library.read(path) {
        Ok(file) => (file.text, file.lossy),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let (first, last) = with(c, |all| all.get_mut(&doc).map_or((None, None), |k| (k.opened.take(), k.last.clone())));
            let replaced = last.or_else(|| first.clone());
            about_to_change(c, doc, first, text).await;
            // There is no file to keep it from.
            if let Some(replaced) = replaced.filter(|_| reason == SaveReason::Restored) {
                keep(c, doc, replaced, kept::BEFORE_RESTORE).await?;
            }
            return Ok(true);
        }
        Err(e) => {
            to_journal(c, doc, path, text).await;
            return Err(e).ce("Could not save the document");
        }
    };
    if hash(&theirs) == hash(text) {
        free_the_journal(c, doc, text).await;
        return Ok(false);
    }
    if is_new(c, doc, &theirs) && reason != SaveReason::KeepMine {
        to_journal(c, doc, path, text).await;
        both(c, doc, theirs, text).await;
        return Err(CoreError::changed_elsewhere());
    }
    let (first, asked) = with(c, |all| match all.get_mut(&doc) {
        Some(k) => (k.opened.take(), k.asked),
        None => (Some(theirs.clone()), None),
    });
    about_to_change(c, doc, first, text).await;
    match reason {
        // Both were kept when it was found, unless it was changed once more.
        SaveReason::KeepMine if asked != Some(hash(&theirs)) => {
            keep(c, doc, theirs, kept::ELSEWHERE).await?;
        }
        SaveReason::Restored => {
            keep(c, doc, theirs, kept::BEFORE_RESTORE).await?;
        }
        _ => {}
    }
    if lossy {
        // A version holds only the characters that could be read, so the file itself is kept.
        c.library_of(path).trash(path).ce("Could not move the other file to the trash")?;
    }
    Ok(true)
}

/// `text` is written next: keeps the text the essay was opened with, if this is the first change, and what is left from
/// before a crash.
async fn about_to_change(c: &Core, doc: DocId, first: Option<String>, text: &str) {
    if let Some(first) = first {
        keep_if_possible(c, doc, first, kept::OPENED).await;
    }
    free_the_journal(c, doc, text).await;
    with(c, |all| {
        all.entry(doc).or_default().kept_at.get_or_insert_with(Instant::now);
    });
}

/// Keeps what another program wrote and what is in the editor, once for each time it wrote.
async fn both(c: &Core, doc: DocId, theirs: String, ours: &str) {
    let now = hash(&theirs);
    let (first, opened, last) = with(c, |all| {
        let k = all.entry(doc).or_default();
        if k.asked == Some(now) { (false, None, None) } else { (true, k.opened.take(), k.last.take()) }
    });
    if !first {
        return;
    }
    // Also what the other program wrote over.
    for (text, why) in [(opened, kept::OPENED), (last, kept::WRITING)] {
        if let Some(text) = text {
            keep_if_possible(c, doc, text, why).await;
        }
    }
    for (text, why) in [(theirs, kept::ELSEWHERE), (ours.to_owned(), kept::OURS)] {
        if let Err(e) = keep(c, doc, text, why).await {
            // It is tried again with the next save.
            return tracing::warn!(%e, "a text could not be kept as a version");
        }
    }
    with(c, |all| all.entry(doc).or_default().asked = Some(now));
}

/// The file has `text` now. Keeps a version of it when it is time for one, and says whether it did.
pub(crate) async fn written(c: &Core, doc: DocId, text: &str, reason: SaveReason) -> bool {
    let due = with(c, |all| {
        let k = all.entry(doc).or_default();
        k.hash = hash(text);
        k.last = Some(text.to_owned());
        k.asked = None;
        k.kept_at.is_some_and(|at| at.elapsed() >= EVERY)
    });
    clear_journal(c, doc);
    let why = match reason {
        SaveReason::Explicit => kept::SAVED,
        SaveReason::BeforeClose => kept::CLOSED,
        SaveReason::Autosave if due => kept::WRITING,
        _ => return false,
    };
    keep_if_possible(c, doc, text.to_owned(), why).await
}

/// The file could not be written: the text waits in the journal.
pub(crate) async fn not_written(c: &Core, doc: DocId, path: &Path, text: &str) {
    to_journal(c, doc, path, text).await;
}

/// An essay is closed with everything saved: its text is kept if it was changed since it was opened.
pub(crate) async fn closed(c: &Core, doc: DocId) {
    let last = with(c, |all| {
        let k = all.get_mut(&doc)?;
        let closed = std::mem::replace(k, Known { hash: k.hash, ..Known::default() });
        closed.kept_at.and(closed.last)
    });
    if let Some(last) = last {
        keep_if_possible(c, doc, last, kept::CLOSED).await;
    }
}

/// An essay is closed and its text could not be written, for `why`: it waits in the journal, and is a version.
pub(crate) async fn closed_unsaved(c: &Core, doc: DocId, text: String, why: &CoreError) {
    let why = if why.is_changed_elsewhere() { kept::OURS } else { kept::UNSAVED };
    keep_if_possible(c, doc, text, why).await;
    with(c, |all| {
        if let Some(k) = all.get_mut(&doc) {
            k.open = false;
        }
    });
}

/// What the file holds now.
pub(crate) async fn text_in_file(c: &Core, doc: DocId) -> Result<FileText, CoreError> {
    let path = crate::essays::found(c, doc).await?.path;
    let file = c.library.read(&path).ce("Could not read the essay")?;
    Ok(FileText {
        changed: is_new(c, doc, &file.text),
        read_only: file.lossy.then(|| LOSSY.to_owned()),
        text: file.text,
    })
}

/// The editor has `text` from the file now, and lets go of `before`.
pub(crate) async fn took(c: &Core, doc: DocId, text: String, before: String) -> Result<(), CoreError> {
    let now = hash(&text);
    let (asked, taken) = with(c, |all| all.get(&doc).map_or((None, None), |k| (k.asked, k.taken)));
    // The file no longer has it, so it is kept for good. What the other program wrote over was its own only where the
    // editor had that from there.
    let theirs = asked.is_none() && taken == Some(hash(&before));
    // First, so that nothing is taken as settled when it cannot be kept.
    keep(c, doc, before, if theirs { kept::WRITING } else { kept::OURS }).await?;
    with(c, |all| {
        let k = all.entry(doc).or_default();
        k.hash = now;
        k.asked = None;
        k.taken = Some(now);
        k.last = None;
        // What was asked about is a version already.
        k.opened = (asked != Some(now)).then_some(text);
    });
    clear_journal(c, doc);
    Ok(())
}

/// Whether another program changed the file of an open essay. One that cannot be read is not known to be changed.
pub(crate) fn changed_elsewhere(c: &Core, doc: DocId, path: &Path) -> bool {
    is_open(c, doc) && c.library.read(path).is_ok_and(|file| is_new(c, doc, &file.text))
}

/// What becomes of text from before a crash. One that is not wanted is still a version of the essay.
pub(crate) async fn resolve(c: &Core, doc: DocId, choice: RecoveryChoice) -> Result<Option<String>, CoreError> {
    if choice == RecoveryChoice::Restore {
        return c.journal.read(doc).ce("Could not read recovery");
    }
    // While it is asked which of two texts to keep, the journal holds one of them, and the old one is a version already.
    if with(c, |all| all.get(&doc).is_some_and(|k| k.asked.is_some())) {
        return Ok(None);
    }
    if let Some(text) = c.journal.read(doc).ce("Could not read recovery")?
        && c.doc_meta(doc).await.is_ok()
    {
        keep(c, doc, text, kept::UNSAVED).await?;
    }
    with(c, |all| {
        if let Some(k) = all.get_mut(&doc) {
            k.unsaved = None;
        }
    });
    c.journal.clear(doc).ce("Could not clear recovery")?;
    Ok(None)
}
