//! The crash-recovery journal (`<data>\recovery\`, §5.2).

use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cb_settings::fsx;
use cb_types::{DocId, RecoveryItem, Timestamp};

use crate::encoding;
use crate::fsutil::{self, context};
use crate::library::is_cloud_only;

/// Extension of a journal file (`<doc-id>.md`).
const JOURNAL_EXT: &str = "md";
/// Extension of the one-line sidecar naming the document's file (`<doc-id>.path`).
const SIDECAR_EXT: &str = "path";
/// Suffix of the temp files `fsx` writes beside its targets.
const FSX_TMP_SUFFIX: &str = ".cb-tmp";

/// `recovery\<doc-id>.md` plus a one-line `recovery\<doc-id>.path` sidecar. clear() is called after every successful save
/// and by `RecoveryChoice::Discard`; moved() rewrites the sidecar after a rename, move or Save As.
///
/// Files are written with `cb_settings::fsx` (temp file, then an atomic replace). The journal holds the editor's text
/// exactly (UTF-8, LF, no BOM); the sidecar holds the document's path followed by a newline. The sidecar is written
/// before the journal and removed after it, so a journal always has its sidecar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryJournal {
    dir: PathBuf,
}

impl RecoveryJournal {
    /// Opens the journal folder (`AppDirs::recovery`), creating it if needed. Additive: §4.15 names no constructor.
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&dir).map_err(|e| {
            context(
                e,
                format!("could not create the recovery folder {}", dir.display()),
            )
        })?;
        Ok(Self { dir })
    }

    /// The journal folder, as given to [`RecoveryJournal::open`]. Additive.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Journals the unsaved `text` of `doc`, whose file is `path`.
    ///
    /// The sidecar is rewritten only when the path changed, so a journal write every few seconds costs one atomic
    /// write. [`RecoveryJournal::write_with`] with `fsx::Retry::Standard`.
    pub fn write(&self, doc: DocId, path: &Path, text: &str) -> io::Result<()> {
        self.write_with(doc, path, text, fsx::Retry::Standard)
    }

    /// [`RecoveryJournal::write`] with the retry policy `retry` for each file. Additive: the quit and panic flush
    /// (`RecoveryRegistry::flush_all_sync`, §4.16, §6.4) calls it with `fsx::Retry::None` instead of re-implementing
    /// the journal layout.
    ///
    /// With `fsx::Retry::None` nothing waits or sleeps: the sidecar is read once, and the sidecar (when it must
    /// change) and the journal each get exactly one atomic-write attempt, so a file another process holds fails at
    /// once and the caller moves on (the journal written 2 s after the last edit remains). Nothing is logged in that
    /// mode, because the panic hook may run while the tracing subscriber is the thing that broke.
    pub fn write_with(
        &self,
        doc: DocId,
        path: &Path,
        text: &str,
        retry: fsx::Retry,
    ) -> io::Result<()> {
        if !self.dir.is_dir() {
            // The folder was removed while the app ran (e.g. by a cleanup tool): recreate it rather than lose text.
            fs::create_dir_all(&self.dir).map_err(|e| {
                context(
                    e,
                    format!(
                        "could not create the recovery folder {}",
                        self.dir.display()
                    ),
                )
            })?;
        }
        self.write_sidecar(doc, path, retry)?;
        let journal = self.journal_path(doc);
        fsx::atomic_write_with(&journal, text.as_bytes(), retry)
            .map_err(|e| context(e, format!("could not journal {}", path.display())))
    }

    /// Every journal that may hold text its file does not: newest first. `file_time` is None when the file no longer
    /// exists.
    ///
    /// A journal newer than its file is always offered (§11). A journal that is not newer is offered too unless the
    /// file's text equals the journal's: a file can get a newer modification time from somewhere else while unsaved
    /// text waits in the journal (OneDrive bringing in an edit made on another PC, another editor, a restore), and
    /// that is exactly when the journal must not be hidden. Comparing reads the file, which is local for a document
    /// edited here; a cloud-only file is not read (that would download it) and its journal is offered. (Design note:
    /// this widens §11's "newer than its file" so that no journaled text is ever silently skipped.)
    ///
    /// Files in the folder that are not `<doc-id>.md` journals are ignored. A journal whose sidecar is missing or
    /// unreadable is still returned (its text is the point), with an empty `path` and no `file_time`: the caller knows
    /// the document's path from its own records. A journal that cannot be read is skipped and logged; a missing folder
    /// means no journals.
    pub fn pending(&self) -> io::Result<Vec<RecoveryItem>> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(context(
                    e,
                    format!("could not list the recovery folder {}", self.dir.display()),
                ));
            }
        };
        let mut out = Vec::new();
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(e) => {
                    tracing::warn!(error = %e, "skipping an unreadable recovery folder entry");
                    continue;
                }
            };
            let Some(doc) = journal_doc(&entry.file_name()) else {
                continue;
            };
            match self.pending_item(doc) {
                Ok(Some(item)) => out.push(item),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(doc = %doc, error = %e, "skipping a recovery journal that cannot be read");
                }
            }
        }
        out.sort_by_key(|item| std::cmp::Reverse(item.journal_time));
        Ok(out)
    }

    /// The journal of `doc`, unless its file was saved after it with the same text.
    fn pending_item(&self, doc: DocId) -> io::Result<Option<RecoveryItem>> {
        let journal = self.journal_path(doc);
        let journal_time = to_timestamp(fs::metadata(&journal)?.modified()?);
        let Some(journal_text) = self.read(doc)? else {
            return Ok(None);
        };
        let path = match self.read_sidecar(doc) {
            Ok(path) => path,
            Err(e) => {
                tracing::warn!(doc = %doc, error = %e, "the recovery sidecar cannot be read");
                None
            }
        };
        let file_time = match &path {
            Some(p) => match fs::metadata(p) {
                Ok(meta) => meta.modified().ok().map(to_timestamp),
                Err(e) if e.kind() == io::ErrorKind::NotFound => None,
                Err(e) => {
                    tracing::warn!(doc = %doc, error = %e, "cannot tell when the journaled document was saved");
                    None
                }
            },
            None => None,
        };
        if let (Some(f), Some(p)) = (file_time, &path)
            && journal_time <= f
        {
            match file_has_text(p, &journal_text) {
                Some(true) => {
                    tracing::debug!(doc = %doc, "a recovery journal is older than its file, which has its text; not offered");
                    return Ok(None);
                }
                Some(false) => {
                    tracing::info!(doc = %doc, "the file changed after its recovery journal was written; offering the journal");
                }
                None => {
                    tracing::debug!(doc = %doc, "a recovery journal older than its file could not be compared; offering it");
                }
            }
        }
        Ok(Some(RecoveryItem {
            doc,
            path: path.unwrap_or_default(),
            journal_text,
            journal_time,
            file_time,
        }))
    }

    /// The journal text of `doc`, if there is one.
    ///
    /// Text that is not valid UTF-8 (a damaged journal) is decoded with U+FFFD for the damage and logged.
    pub fn read(&self, doc: DocId) -> io::Result<Option<String>> {
        let journal = self.journal_path(doc);
        match fsutil::read(&journal) {
            Ok(bytes) => Ok(Some(match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(e) => {
                    tracing::warn!(doc = %doc, "the recovery journal is not valid UTF-8; damaged bytes are replaced");
                    String::from_utf8_lossy(e.as_bytes()).into_owned()
                }
            })),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(context(e, format!("could not read {}", journal.display()))),
        }
    }

    /// Deletes the journal and sidecar of `doc` (no error if there are none).
    ///
    /// Temp files an interrupted journal write left behind are removed too (best effort).
    pub fn clear(&self, doc: DocId) -> io::Result<()> {
        let journal = self.journal_path(doc);
        let sidecar = self.sidecar_path(doc);
        fsutil::remove_file_if_exists(&journal)
            .map_err(|e| context(e, format!("could not delete {}", journal.display())))?;
        for tmp in [tmp_path(&journal), tmp_path(&sidecar)] {
            if let Err(e) = fsutil::remove_file_if_exists(&tmp) {
                tracing::debug!(file = %tmp.display(), error = %e, "could not delete a leftover temp file");
            }
        }
        fsutil::remove_file_if_exists(&sidecar)
            .map_err(|e| context(e, format!("could not delete {}", sidecar.display())))
    }

    /// Records that the file of `doc` is now `to` (rename, move or Save As).
    ///
    /// Only a document with a journal (or a sidecar) is recorded; for a document without unsaved text there is
    /// nothing to recover, so nothing is written.
    pub fn moved(&self, doc: DocId, to: &Path) -> io::Result<()> {
        let has_journal = fsutil::exists(&self.journal_path(doc))?;
        let has_sidecar = fsutil::exists(&self.sidecar_path(doc))?;
        if has_journal || has_sidecar {
            self.write_sidecar(doc, to, fsx::Retry::Standard)?;
        }
        Ok(())
    }

    fn journal_path(&self, doc: DocId) -> PathBuf {
        self.dir.join(format!("{doc}.{JOURNAL_EXT}"))
    }

    fn sidecar_path(&self, doc: DocId) -> PathBuf {
        self.dir.join(format!("{doc}.{SIDECAR_EXT}"))
    }

    /// Writes the sidecar unless it already names `path` (reading and writing as `retry` allows; nothing is logged
    /// under `fsx::Retry::None`).
    fn write_sidecar(&self, doc: DocId, path: &Path, retry: fsx::Retry) -> io::Result<()> {
        let line = match path.to_str() {
            Some(s) => s.to_owned(),
            None => {
                if retry == fsx::Retry::Standard {
                    tracing::warn!(doc = %doc, "the document path is not valid Unicode; the recovery sidecar keeps an approximation");
                }
                path.to_string_lossy().into_owned()
            }
        };
        if matches!(self.read_sidecar_line(doc, retry), Ok(Some(existing)) if existing == line) {
            return Ok(());
        }
        let sidecar = self.sidecar_path(doc);
        fsx::atomic_write_with(&sidecar, format!("{line}\n").as_bytes(), retry)
            .map_err(|e| context(e, format!("could not write {}", sidecar.display())))
    }

    /// The path line of `doc`'s sidecar; read once without retrying under `fsx::Retry::None`.
    fn read_sidecar_line(&self, doc: DocId, retry: fsx::Retry) -> io::Result<Option<String>> {
        let sidecar = self.sidecar_path(doc);
        let bytes = match retry {
            fsx::Retry::Standard => fsutil::read(&sidecar),
            fsx::Retry::None => fs::read(&sidecar),
        };
        match bytes {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes);
                let line = text
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches('\r');
                Ok((!line.is_empty()).then(|| line.to_owned()))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn read_sidecar(&self, doc: DocId) -> io::Result<Option<PathBuf>> {
        Ok(self
            .read_sidecar_line(doc, fsx::Retry::Standard)?
            .map(PathBuf::from))
    }
}

/// Whether the file at `path` holds exactly `text` (decoded as `Library::read` decodes it). None when that cannot be
/// told without downloading a cloud-only file, or the file cannot be read.
fn file_has_text(path: &Path, text: &str) -> Option<bool> {
    let meta = fs::metadata(path).ok()?;
    if is_cloud_only(meta.file_attributes()) {
        return None;
    }
    let bytes = fsutil::read(path).ok()?;
    Some(encoding::decode(&bytes).text == text)
}

/// The document of a journal file name (`<doc-id>.md`, extension in any case).
fn journal_doc(name: &std::ffi::OsStr) -> Option<DocId> {
    let name = name.to_str()?;
    let (stem, ext) = name.rsplit_once('.')?;
    if !ext.eq_ignore_ascii_case(JOURNAL_EXT) {
        return None;
    }
    stem.parse().ok()
}

fn tmp_path(target: &Path) -> PathBuf {
    let mut s = target.as_os_str().to_owned();
    s.push(FSX_TMP_SUFFIX);
    PathBuf::from(s)
}

fn to_timestamp(t: SystemTime) -> Timestamp {
    Timestamp::try_from(t).unwrap_or(Timestamp::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_names() {
        let doc = DocId::new();
        assert_eq!(journal_doc(format!("{doc}.md").as_ref()), Some(doc));
        assert_eq!(journal_doc(format!("{doc}.MD").as_ref()), Some(doc));
        assert_eq!(journal_doc(format!("{doc}.path").as_ref()), None);
        assert_eq!(journal_doc(format!("{doc}.md.cb-tmp").as_ref()), None);
        assert_eq!(journal_doc("notes.md".as_ref()), None);
    }
}
