//! What has been deleted and can still be brought back: notes, essays, folders, dialogues and lessons in one list.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{CourseId, DialogueId, EntryId, FolderContents, Timestamp};

/// One thing in the trash.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashRef {
    Note(EntryId),
    /// An essay or a folder: its path in the library's trash folder.
    File(PathBuf),
    Dialogue(DialogueId),
    Lessons(CourseId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashKind {
    Note,
    Essay,
    Folder,
    Dialogue,
    Lessons,
}

/// One row of the trash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashItem {
    pub what: TrashRef,
    pub kind: TrashKind,
    pub title: String,
    /// `None` for a file that was put there before this was written down, or by another program.
    pub deleted_at: Option<Timestamp>,
    /// What a folder holds.
    #[serde(default)]
    pub holds: Option<FolderContents>,
}

/// The last deleted first; what has no date comes last.
pub fn sort_trash(items: &mut [TrashItem]) {
    items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then_with(|| a.title.cmp(&b.title)));
}
