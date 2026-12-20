//! Keeping the essays in another folder. The change is made at the next start: while the app runs, open essays are
//! saved where they are. Essays that stay in the old folder stay on the list, and can be renamed and deleted there.

use std::path::{Path, PathBuf};

use cb_api::CoreError;
use cb_docs::Library;
use cb_store::Store;
use cb_types::settings::{Settings, SettingsEdit};
use cb_types::{EssaysFolder, LeftBehind};
use serde::{Deserialize, Serialize};
use serde::de::DeserializeOwned;

use crate::api::{Ce as _, Core};

/// In `app_meta`, as JSON.
const ASKED: &str = "essays_folder.asked";
const FORMER: &str = "essays_folder.former";
const LEFT: &str = "essays_folder.left";

/// What was asked for, until the next start.
#[derive(Serialize, Deserialize)]
struct Asked {
    from: PathBuf,
    to: PathBuf,
    moves: bool,
}

async fn read<T: DeserializeOwned>(store: &Store, key: &str) -> Option<T> {
    let json = store.meta().get(key.into()).await.ok()??;
    serde_json::from_str::<Option<T>>(&json).ok()?
}

async fn write<T: Serialize>(store: &Store, key: &str, value: Option<&T>) -> Result<(), CoreError> {
    const WHAT: &str = "Couldn't keep the folder for essays";
    let json = serde_json::to_string(&value).ce(WHAT)?;
    store.meta().set(key.into(), json).await.ce(WHAT)
}

/// The folders essays were left in earlier.
pub(crate) async fn former(store: &Store) -> Vec<Library> {
    let folders: Vec<PathBuf> = read(store, FORMER).await.unwrap_or_default();
    folders.into_iter().filter_map(|f| Library::open(f).ok()).collect()
}

impl Core {
    /// The folder of essays that `path` is in.
    pub(crate) fn library_of(&self, path: &Path) -> &Library {
        std::iter::once(&self.library).chain(self.former_libraries()).find(|l| l.holds(path)).unwrap_or(&self.library)
    }

    /// The folders essays were left in when the person chose another one.
    pub(crate) fn former_libraries(&self) -> impl Iterator<Item = &Library> {
        self.former.get().into_iter().flatten()
    }
}

pub(crate) async fn view(c: &Core) -> EssaysFolder {
    let now = c.library.root().to_path_buf();
    let next = c.settings().library_dir;
    let asked = read::<Asked>(&c.store, ASKED).await;
    EssaysFolder {
        moves: asked.is_some_and(|a| a.moves && a.to == next),
        next: (next != now).then_some(next),
        left: read(&c.store, LEFT).await,
        now,
    }
}

/// Asks for `to` at the next start; the present folder takes that back. Returns the edit of the settings that belongs
/// to it.
pub(crate) async fn ask(c: &Core, to: PathBuf, moves: bool) -> Result<SettingsEdit, CoreError> {
    let from = c.library.root().to_path_buf();
    let to = if to == from { from.clone() } else { usable(c, to)? };
    let asked = (to != from).then(|| Asked { from, to: to.clone(), moves });
    write(&c.store, ASKED, asked.as_ref()).await?;
    Ok(SettingsEdit::set("/library_dir", serde_json::json!(to)))
}

/// `to`, if essays can be kept there.
fn usable(c: &Core, to: PathBuf) -> Result<PathBuf, CoreError> {
    const WHAT: &str = "Essays can't be kept in that folder";
    let own = [c.dirs.data.clone(), c.dirs.config.clone(), c.library.root().join(cb_docs::TRASH_DIR)];
    if own.into_iter().filter_map(|dir| Library::open(dir).ok()).any(|dir| dir.root() == to || dir.holds(&to)) {
        return Err(CoreError::new(WHAT, format!("{} uses it itself. Choose another one.", cb_types::APP_NAME), false));
    }
    let library = Library::open(to).ce(WHAT)?;
    // Windows tells only by trying whether a folder can be written to.
    let probe = library.root().join(format!(".{}-{}", cb_types::APP_NAME, std::process::id()));
    std::fs::create_dir(&probe).and_then(|()| std::fs::remove_dir(&probe)).ce(WHAT)?;
    Ok(library.root().to_path_buf())
}

/// Does what was asked for before this start. `c` has the new folder open already.
pub(crate) async fn finish(c: &std::sync::Arc<Core>) {
    let Some(Asked { from, to, moves }) = read(&c.store, ASKED).await else { return };
    if to != c.library.root() {
        // The folder was changed in another way since.
        write::<Asked>(&c.store, ASKED, None).await.ok();
        return;
    }
    let mut moved = cut_off(c, &from).await;
    let left = match Library::open(from.clone()) {
        Ok(old) if moves => old.relocate(&c.library, |from, to| moved.push((from.to_path_buf(), to.to_path_buf()))),
        Ok(_) => Ok(0),
        Err(e) => Err(e),
    };
    // Also after an error: what did move is on the list in its new place.
    for (from, to) in moved {
        let gone = c.library.in_trash(&to);
        crate::essays::moved(c, from, to, None, gone).await;
    }
    if moves {
        crate::trash::follow_library(c, &from, &to).await;
    }
    let left = left.unwrap_or_else(|e| {
        tracing::error!(%e, folder = %from.display(), "the essays could not be moved");
        if moves { 1 } else { 0 }
    });
    let mut former: Vec<PathBuf> = read(&c.store, FORMER).await.unwrap_or_default();
    former.retain(|f| *f != to && *f != from);
    if !moves || left > 0 {
        former.push(from.clone());
    }
    let left = (left > 0).then(|| LeftBehind { folder: from, essays: left });
    let kept = async {
        write(&c.store, FORMER, Some(&former)).await?;
        write(&c.store, LEFT, left.as_ref()).await?;
        write::<Asked>(&c.store, ASKED, None).await
    };
    if let Err(e) = kept.await {
        tracing::error!(%e, "could not record where the essays were");
    }
    // The folder may hold essays already.
    if let Err(e) = crate::shelf::look(c).await {
        tracing::warn!(%e, "the essays in the new folder could not be listed");
    }
}

/// The essays that an earlier start moved without getting to record it.
async fn cut_off(c: &Core, from: &Path) -> Vec<(PathBuf, PathBuf)> {
    let known = c.store.docs().recent(u32::MAX).await.unwrap_or_default();
    let paths = known.into_iter().map(|(doc, _)| doc.path);
    paths
        .filter_map(|old| {
            let new = c.library.root().join(old.strip_prefix(from).ok()?);
            (!old.exists() && new.is_file()).then_some((old, new))
        })
        .collect()
}

/// The same settings with the standard folder, for when the chosen one can't be opened.
#[must_use]
pub fn with_standard_folder(settings: &Settings, dirs: &cb_settings::AppDirs) -> Settings {
    Settings { library_dir: dirs.default_library.clone(), ..settings.clone() }
}
