//! The trash: deleted notes, essays and dialogues in one list, bringing one back, and deleting for good.
//!
//! Notes and dialogues carry the time they were deleted. A file cannot, nor where it was, so both are written down beside
//! it (`library.trash` in the store's small facts) when an essay goes into the library's trash folder.

use std::path::{Path, PathBuf};

use cb_api::CoreError;
use cb_types::{CoreEvent, DeleteMode, Timestamp, TrashItem, TrashKind, TrashRef, sort_trash};
use serde::{Deserialize, Serialize};

use crate::api::{Ce as _, Core};
use crate::{essays, shelf};

const FILES: &str = "library.trash";

/// Where a file in the trash comes from.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Origin {
    /// Its path in the trash.
    path: PathBuf,
    was: PathBuf,
    /// The title as it was typed; the trash may have had to number the file's name.
    title: Option<String>,
    at: Timestamp,
}

async fn origins(c: &Core) -> Vec<Origin> {
    let kept = c.store.meta().get(FILES.into()).await.ok().flatten();
    kept.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default()
}

async fn keep_origins(c: &Core, origins: &[Origin]) {
    let kept = match serde_json::to_string(origins) {
        Ok(json) => c.store.meta().set(FILES.into(), json).await.map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = kept {
        tracing::warn!(%e, "could not write down where an essay in the trash comes from");
    }
}

/// Moves a file or folder to the trash. The caller holds `Core::doc_files`, as for the other functions about files here.
pub(crate) async fn throw_away(c: &Core, path: PathBuf) -> Result<PathBuf, CoreError> {
    if !c.library_of(&path).holds(&path) {
        let why = "It is kept outside the folder for essays. Delete it in Explorer.";
        return Err(CoreError::new("Could not move to the trash", why, false));
    }
    let title = if path.is_dir() {
        path.file_name().map(|n| n.to_string_lossy().into_owned())
    } else {
        c.store.docs().by_path(path.clone()).await.ok().flatten().map(|d| d.title)
    };
    let to = c.library_of(&path).trash(&path).map_err(|e| shelf::refused(&path, "deleted", &e))?;
    let mut all = origins(c).await;
    all.retain(|o| o.path != to);
    all.push(Origin { path: to.clone(), was: path.clone(), title, at: Timestamp::now() });
    keep_origins(c, &all).await;
    essays::moved(c, path, to.clone(), None, true).await;
    Ok(to)
}

/// Brings a file back from the trash, into `to_dir` or to where it was, under the name it had.
pub(crate) async fn bring_back(c: &Core, from: PathBuf, to_dir: Option<&Path>) -> Result<PathBuf, CoreError> {
    let mut all = origins(c).await;
    let origin = all.iter().find(|o| o.path == from).cloned();
    let mut was = origin.as_ref().map_or_else(|| from.clone(), |o| o.was.clone());
    if let (Some(dir), Some(name)) = (to_dir, was.file_name()) {
        was = dir.join(name);
    }
    let to = c.library_of(&from).put_back(&from, &was).map_err(|e| shelf::refused(&from, "brought back", &e))?;
    // The title of a folder is its name, and not that of the essays in it.
    let named = origin.and_then(|o| o.title).filter(|_| !to.is_dir() && to.file_stem() == was.file_stem());
    // First: what was deleted from this folder earlier follows it with the move.
    all.retain(|o| o.path != from);
    keep_origins(c, &all).await;
    essays::moved(c, from, to.clone(), named, false).await;
    Ok(to)
}

/// The folder `from` is called `to` now. What was deleted from it comes back there.
pub(crate) async fn follow_folder(c: &Core, from: &Path, to: &Path) {
    let mut all = origins(c).await;
    let mut changed = false;
    for o in &mut all {
        // The folder itself stays where it was: that is where it comes back to.
        if o.was != from
            && let Some(now) = cb_store::Docs::path_after(&o.was, from, to)
        {
            o.was = now;
            changed = true;
        }
    }
    if changed {
        keep_origins(c, &all).await;
    }
}

/// The essays are kept in `to` instead of `from` now, and their trash came along.
pub(crate) async fn follow_library(c: &Core, from: &Path, to: &Path) {
    let mut all = origins(c).await;
    for o in &mut all {
        let now = |path: &Path| cb_store::Docs::path_after(path, from, to);
        if let Some(path) = now(&o.path).filter(|path| path.exists() && !o.path.exists()) {
            o.was = now(&o.was).unwrap_or_else(|| o.was.clone());
            o.path = path;
        }
    }
    keep_origins(c, &all).await;
}

/// Everything in the trash, the last deleted first.
pub(crate) async fn list(c: &Core) -> Result<Vec<TrashItem>, CoreError> {
    const FAILED: &str = "Could not read the trash";
    let mut items = Vec::new();
    for (id, title, at) in c.store.entries().trashed().await.ce(FAILED)? {
        let title = title.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
        items.push(TrashItem {
            what: TrashRef::Note(id),
            kind: TrashKind::Note,
            title: title.chars().take(200).collect(),
            deleted_at: Some(at),
            holds: None,
        });
    }
    for t in c.store.dialogues().trashed().await.ce(FAILED)? {
        items.push(TrashItem {
            what: TrashRef::Dialogue(t.dialogue.id),
            kind: TrashKind::Dialogue,
            title: t.dialogue.title,
            deleted_at: Some(t.deleted_at),
            holds: None,
        });
    }
    for (id, title, deleted_at) in crate::lessons::trashed(c).await? {
        items.push(TrashItem { what: TrashRef::Lessons(id), kind: TrashKind::Lessons, title, deleted_at, holds: None });
    }
    let origins = origins(c).await;
    let mut files = c.library.trashed().ce(FAILED)?;
    // A folder the essays were in before may be away, such as on a drive that is not there; the rest is still shown.
    files.extend(c.former_libraries().flat_map(|l| l.trashed().unwrap_or_default()));
    for path in files {
        let origin = origins.iter().find(|o| o.path == path);
        let folder = path.is_dir();
        let name = if folder { path.file_name() } else { path.file_stem() };
        let name = name.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        items.push(TrashItem {
            title: origin.and_then(|o| o.title.clone()).filter(|t| !t.trim().is_empty()).unwrap_or(name),
            kind: if folder { TrashKind::Folder } else { TrashKind::Essay },
            deleted_at: origin.map(|o| o.at),
            holds: if folder { shelf::contents(c, path.clone()).await.ok() } else { None },
            what: TrashRef::File(path),
        });
    }
    sort_trash(&mut items);
    Ok(items)
}

/// Takes one thing out of the trash, back to where it was.
pub(crate) async fn restore(c: &Core, what: TrashRef) -> Result<(), CoreError> {
    match what {
        TrashRef::Note(id) => {
            c.store.entries().delete(id, DeleteMode::Restore).await.ce("Could not bring the note back")?;
            c.emit_summary(id).await;
            c.emit(CoreEvent::EntryRestored(id));
        }
        TrashRef::Dialogue(id) => c.dialogue.restore(id).await.ce("Could not bring the dialogue back")?,
        TrashRef::File(path) => {
            let _files = c.doc_files.lock().await;
            bring_back(c, path, None).await?;
        }
        TrashRef::Lessons(id) => crate::lessons::restore(c, id).await?,
    }
    Ok(())
}

/// Deletes these for good and says how many are gone. Each step takes only what is in the trash at that moment, so
/// something that was brought back meanwhile stays.
pub(crate) async fn delete_for_good(c: &Core, what: Vec<TrashRef>) -> Result<u32, CoreError> {
    const FAILED: &str = "Could not delete everything for good";
    let (mut notes, mut dialogues, mut files, mut lessons) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for w in what {
        match w {
            TrashRef::Note(id) => notes.push(id),
            TrashRef::Dialogue(id) => dialogues.push(id),
            TrashRef::File(path) => files.push(path),
            TrashRef::Lessons(id) => lessons.push(id),
        }
    }
    let mut gone = c.store.entries().purge(notes).await.ce(FAILED)?.len();
    gone += c.store.dialogues().purge(dialogues).await.ce(FAILED)?.len();
    gone += c.store.lessons().purge(lessons).await.ce(FAILED)?.len();
    if !files.is_empty() {
        let _files = c.doc_files.lock().await;
        let mut origins = origins(c).await;
        let mut failed = None;
        for path in files {
            if let Err(e) = c.library_of(&path).delete_for_good(&path) {
                failed = Some(e);
                continue;
            }
            gone += 1;
            origins.retain(|o| o.path != path);
            for doc in c.store.docs().forget_path(path).await.ce(FAILED)? {
                if let Err(e) = c.journal.clear(doc) {
                    tracing::warn!(%e, "could not clear the recovery copy of a deleted essay");
                }
            }
        }
        keep_origins(c, &origins).await;
        if let Some(e) = failed {
            return Err(e).ce(FAILED);
        }
    }
    if gone > 0 {
        c.emit(CoreEvent::ListsChanged);
    }
    Ok(u32::try_from(gone).unwrap_or(u32::MAX))
}
