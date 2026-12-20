//! Adds the notes and dialogues of an older copy of the app's data to the present ones (§9.6). The older copy is only
//! read, and what is here already is left alone, so doing it twice changes nothing.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cb_api::CoreError;
use cb_types::{BroughtIn, CoreEvent};

use crate::adopt::clear;
use crate::api::{Ce as _, Core};
use crate::start::DB_FILE;

const TITLE: &str = "Couldn't bring in the notes";
/// How deep below the chosen folder the database may lie: someone may choose `AppData\Local\CommonBook`, or the folder
/// of a whole profile copied from an old PC.
const MOST_LEVELS: usize = 6;
const MOST_FOLDERS: usize = 5_000;

pub(crate) async fn bring_in(c: &Arc<Core>, folder: PathBuf) -> Result<BroughtIn, CoreError> {
    let _one = c.backup.making.lock().await;
    let work = c.dirs.data.join("bringing-in");
    let (present, dir) = (c.dirs.data.join(DB_FILE), work.clone());
    let copy = tokio::task::spawn_blocking(move || {
        let found = find_database(&folder, &present).ok_or_else(|| {
            CoreError::new(
                "No other notes in that folder",
                "Choose the folder named CommonBook or Common that holds the older notes.",
                false,
            )
        })?;
        tracing::info!(from = %found.display(), "bringing in notes");
        clear(&dir).and_then(|()| std::fs::create_dir_all(&dir)).ce(TITLE)?;
        cb_store::prepare_import(&found, &dir).ce(TITLE)
    })
    .await
    .unwrap_or_else(|e| Err(CoreError::internal(e.to_string())));
    let added = match copy {
        Ok(copy) => c.store.add_from(copy).await.ce(TITLE),
        Err(e) => Err(e),
    };
    if let Err(e) = clear(&work) {
        tracing::warn!(%e, "could not remove the copy the notes were brought in from");
    }
    let added = added?;
    tracing::info!(notes = added.notes, dialogues = added.dialogues, "notes brought in");
    c.emit(CoreEvent::ListsChanged);
    c.emit(CoreEvent::LessonsChanged);
    Ok(BroughtIn { notes: added.notes, dialogues: added.dialogues })
}

/// The notes database in `folder` or nearest below it, other than the `present` one and its backups.
fn find_database(folder: &Path, present: &Path) -> Option<PathBuf> {
    let present = present.canonicalize().ok();
    let mut queue = VecDeque::from([(folder.to_path_buf(), 0)]);
    for _ in 0..MOST_FOLDERS {
        let (dir, level) = queue.pop_front()?;
        let db = dir.join(DB_FILE);
        if db.is_file() && db.canonicalize().ok() != present {
            return Some(db);
        }
        if level == MOST_LEVELS {
            continue;
        }
        let mut below: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            // Links are not followed, and an older copy's own backups are older still.
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && e.file_name() != "backups")
            .map(|e| e.path())
            .collect();
        below.sort();
        queue.extend(below.into_iter().map(|d| (d, level + 1)));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_nearest_older_database() {
        let dir = tempfile::tempdir().expect("tempdir");
        let put = |rel: &str| {
            let path = dir.path().join(rel).join(DB_FILE);
            std::fs::create_dir_all(path.parent().expect("dir")).expect("mkdir");
            std::fs::write(&path, b"db").expect("write");
            path
        };
        let present = put(r"Local\Common\data");
        assert_eq!(find_database(&dir.path().join("Local"), &present), None, "not the notes that are open");
        put(r"Local\Common\data\backups\2026-12-01 10-00-00");
        assert_eq!(find_database(&dir.path().join("Local"), &present), None);
        let old = put(r"Local\CommonBook\data");
        for chosen in ["", "Local", r"Local\CommonBook", r"Local\CommonBook\data"] {
            assert_eq!(find_database(&dir.path().join(chosen), &present).as_ref(), Some(&old), "{chosen}");
        }
        // One backup can be chosen by itself.
        let one = dir.path().join(r"Local\Common\data\backups\2026-12-01 10-00-00");
        assert_eq!(find_database(&one, &present), Some(one.join(DB_FILE)));
        assert_eq!(find_database(&dir.path().join("nowhere"), &present), None);
    }
}
