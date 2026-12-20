//! The essays and their folders in the stand-in core. Files come into its library only through the app itself or an
//! export, and none goes away by itself, so there is nothing to follow.

use std::path::{Path, PathBuf};

use cb_types::title::is_untitled;
use cb_types::{CoreEvent, DocId, FolderContents, Shelf, ShelfFolder, Timestamp};

use super::library::{Library, Moves};
use super::state::{Fx, State, not_found};
use crate::CoreError;

/// Whether the library shows a file of this name as an essay.
fn is_essay(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["md", "markdown", "txt"].iter().any(|d| e.eq_ignore_ascii_case(d)))
}

impl Library {
    /// Every folder that is shown, parents first, and the essays in them.
    fn walk(&self, dir: &Path, parent: Option<u32>, shelf: &mut Shelf, files: &mut Vec<(PathBuf, Option<u32>)>) {
        for node in self.children(dir) {
            if !node.is_dir {
                if is_essay(&node.path) {
                    files.push((node.path, parent));
                }
                continue;
            }
            let ix = u32::try_from(shelf.folders.len()).unwrap_or(u32::MAX);
            let holds = self.contents(&node.path).unwrap_or_default();
            shelf.folders.push(ShelfFolder {
                path: node.path.clone(),
                name: node.name,
                parent,
                only_other_files: holds.essays == 0 && holds.others > 0,
            });
            self.walk(&node.path, Some(ix), shelf, files);
        }
    }

    pub(super) fn contents(&self, dir: &Path) -> Result<FolderContents, CoreError> {
        if !self.is_dir(dir) {
            return Err(not_found("folder"));
        }
        let mut found = FolderContents::default();
        for (path, folder) in self.below(dir) {
            match (folder, is_essay(path)) {
                (true, _) => found.folders += 1,
                (false, true) => found.essays += 1,
                (false, false) => found.others += 1,
            }
        }
        Ok(found)
    }
}

impl State {
    pub(super) fn shelf(&mut self, fx: &mut Fx) -> Shelf {
        let mut shelf = Shelf { root: self.library.root().to_path_buf(), ..Shelf::default() };
        let mut files = Vec::new();
        let root = shelf.root.clone();
        self.library.walk(&root, None, &mut shelf, &mut files);
        let mut found_some = false;
        // As old as a file that was always there: below the essays made while the app runs.
        let long_ago = Timestamp::from_second(1_700_000_000).unwrap_or_default();
        for (minute, (path, _)) in (0_i64..).zip(&files) {
            if self.library.doc_at(path).is_some() {
                continue;
            }
            let at = Timestamp::from_second(long_ago.as_second() + minute * 60).unwrap_or(long_ago);
            found_some |= self.library.found(path, DocId::made_at(at), at);
        }
        if found_some {
            fx.emit(CoreEvent::ListsChanged);
        }
        shelf.essays = self.library.on_shelf(&files);
        shelf.essays.sort_by_key(|e| std::cmp::Reverse(e.id));
        shelf
    }

    /// Tells of a file or folder that is called `to` now.
    pub(super) fn path_moved(&mut self, from: &Path, to: &Path, moves: Moves, trashed: bool, fx: &mut Fx) {
        if self.library.is_dir(to) && from != to {
            fx.emit(CoreEvent::FolderMoved { from: from.to_path_buf(), to: to.to_path_buf(), trashed });
        }
        self.apply_moves(moves, trashed, fx);
    }

    /// A file the app did not make has the name somebody gave it, also when that is "Untitled".
    pub(super) fn open_file(&mut self, path: &Path) -> Result<cb_types::OpenedDoc, CoreError> {
        let is_new = self.library.doc_at(path).is_none();
        let opened = self.open_doc(path)?;
        if is_new && is_untitled(&opened.meta.title) {
            self.library.named_by_a_person(path);
        }
        Ok(opened)
    }
}
