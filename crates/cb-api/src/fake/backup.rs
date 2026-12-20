//! Backups in memory: what the Backups page needs, with nothing behind it. A folder whose name contains "Common" holds
//! older notes; bringing them in twice adds nothing.

use std::path::{Path, PathBuf};

use cb_types::{BackupKind, BackupView, Backups, BroughtIn, CoreEvent, Timestamp};

use super::state::{Fx, State};
use crate::CoreError;

#[derive(Default)]
pub(super) struct FakeBackups {
    pub(super) shown: Backups,
    brought_in: Vec<PathBuf>,
}

impl FakeBackups {
    pub(super) fn sample(now: Timestamp) -> Self {
        let hours = |h: i64| now.saturating_sub(jiff::SignedDuration::from_hours(h)).unwrap_or(now);
        let list = [1, 24, 48, 24 * 9].map(|h| BackupView {
            id: format!("{h} hours ago"),
            kind: BackupKind::Daily,
            taken_at: hours(h),
            essays: true,
        });
        let folder = PathBuf::from(r"C:\Users\You\AppData\Local\Common\data\backups");
        Self { shown: Backups { list: list.into(), folder, ..Backups::default() }, brought_in: Vec::new() }
    }
}

impl State {
    pub(super) fn back_up_now(&mut self, fx: &mut Fx) {
        let taken_at = Timestamp::now();
        let id = format!("by hand {taken_at}");
        self.backups.shown.list.insert(0, BackupView { id, kind: BackupKind::ByHand, taken_at, essays: true });
        self.backups.shown.problem = None;
        fx.emit(CoreEvent::BackupsChanged);
    }

    pub(super) fn bring_in_notes(&mut self, folder: &Path, fx: &mut Fx) -> Result<BroughtIn, CoreError> {
        if !folder.to_string_lossy().contains("Common") {
            return Err(CoreError::new(
                "No other notes in that folder",
                "Choose the folder named CommonBook or Common that holds the older notes.",
                false,
            ));
        }
        if self.backups.brought_in.iter().any(|f| f == folder) {
            return Ok(BroughtIn::default());
        }
        self.backups.brought_in.push(folder.to_path_buf());
        fx.emit(CoreEvent::ListsChanged);
        Ok(BroughtIn { notes: 12, dialogues: 1 })
    }
}
