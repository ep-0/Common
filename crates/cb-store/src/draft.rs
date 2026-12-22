//! The CaptureBar draft (DESIGN §4.4, §5.2, §11): `capture\draft.json`, so an unsent capture survives a restart.

use std::io;
use std::path::{Path, PathBuf};

use cb_types::DraftCapture;
use serde::{Deserialize, Serialize};

/// The draft file format version written by this build.
const DRAFT_VERSION: u32 = 1;

/// The CaptureBar draft at data\capture\draft.json ({"v":1,..}; atomic replace, debounced 300 ms). Never expires.
/// A newer or unreadable file is left untouched and loads as no draft.
///
/// Blocking file I/O: never call it on the UI thread or an async runtime's worker threads.
#[derive(Clone, Debug)]
pub struct DraftStore {
    path: PathBuf,
}

/// The on-disk record: `{"v":1, "text":.., "kind":.., "private":.., "context":.., "pending_id":.., "updated_at":..}`.
#[derive(Serialize, Deserialize)]
struct DraftFile {
    v: u32,
    #[serde(flatten)]
    draft: DraftCapture,
}

/// Only the version, read first so a newer file is never misread.
#[derive(Deserialize)]
struct Version {
    v: u32,
}

impl DraftStore {
    /// The draft file `draft.json` inside `dir` (the `capture` data folder). Does no I/O.
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("draft.json"),
        }
    }

    /// The saved draft, if any. A missing, unreadable or newer-version file loads as `None` (and is not modified).
    pub fn load(&self) -> io::Result<Option<DraftCapture>> {
        let bytes = match std::fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        match serde_json::from_slice::<Version>(&bytes) {
            Ok(Version { v: DRAFT_VERSION }) => {}
            Ok(Version { v }) => {
                tracing::warn!(
                    version = v,
                    "the capture draft was written by a newer version; ignoring it"
                );
                return Ok(None);
            }
            Err(e) => {
                tracing::warn!(error = %e, "the capture draft is unreadable; ignoring it");
                return Ok(None);
            }
        }
        match serde_json::from_slice::<DraftFile>(&bytes) {
            Ok(f) => Ok(Some(f.draft)),
            Err(e) => {
                tracing::warn!(error = %e, "the capture draft is unreadable; ignoring it");
                Ok(None)
            }
        }
    }

    /// The version of the file on disk when it is newer than this build understands.
    fn newer_on_disk(&self) -> Option<u32> {
        let bytes = std::fs::read(&self.path).ok()?;
        serde_json::from_slice::<Version>(&bytes)
            .ok()
            .map(|f| f.v)
            .filter(|&v| v > DRAFT_VERSION)
    }

    /// Saves the draft with `cb_settings::fsx::atomic_write`; `None` clears it.
    ///
    /// A draft file written by a newer version is never overwritten or deleted (§4.3 "left untouched"): the call
    /// logs a warning and returns Ok without writing, so this build's draft is simply not persisted.
    pub fn save(&self, d: Option<&DraftCapture>) -> io::Result<()> {
        if let Some(v) = self.newer_on_disk() {
            tracing::warn!(
                version = v,
                "the capture draft was written by a newer version; not overwriting it"
            );
            return Ok(());
        }
        let Some(draft) = d else {
            return match std::fs::remove_file(&self.path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        };
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let file = DraftFile {
            v: DRAFT_VERSION,
            draft: draft.clone(),
        };
        let bytes = serde_json::to_vec(&file).map_err(io::Error::other)?;
        cb_settings::fsx::atomic_write(&self.path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use cb_types::{CaptureContext, DocId, EntryId, EntryKind, Timestamp};

    use super::*;

    fn draft() -> DraftCapture {
        DraftCapture {
            text: "\"The unexamined life\" - Socrates #ethics".to_owned(),
            kind: Some(EntryKind::Quote),
            private: true,
            context: Some(CaptureContext {
                doc: DocId::new(),
                paragraph: 3,
                doc_title: "Essay".to_owned(),
            }),
            pending_id: Some(EntryId::new()),
            source: None,
            passage: None,
            lesson: None,
            video: None,
            updated_at: Timestamp::now(),
        }
    }

    #[test]
    fn round_trips_with_pending_id_and_clears() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = DraftStore::new(&dir.path().join("capture"));
        assert_eq!(store.load().expect("load"), None, "no file yet");
        let d = draft();
        store.save(Some(&d)).expect("save");
        let raw: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.path().join("capture").join("draft.json")).expect("read"),
        )
        .expect("json");
        assert_eq!(raw["v"], 1, "versioned record");
        assert!(raw["pending_id"].is_string());
        assert_eq!(store.load().expect("load"), Some(d));
        store.save(None).expect("clear");
        assert_eq!(store.load().expect("load"), None);
        store.save(None).expect("clearing twice is fine");
    }

    #[test]
    fn newer_or_broken_files_load_as_none_and_stay_untouched() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = DraftStore::new(dir.path());
        let path = dir.path().join("draft.json");
        let newer = br#"{"v":99,"text":"from the future"}"#;
        std::fs::write(&path, newer).expect("write");
        assert_eq!(store.load().expect("load"), None);
        assert_eq!(std::fs::read(&path).expect("read"), newer, "left untouched");
        // Neither saving nor clearing replaces a newer file.
        store.save(Some(&draft())).expect("save");
        assert_eq!(
            std::fs::read(&path).expect("read"),
            newer,
            "not overwritten"
        );
        store.save(None).expect("clear");
        assert_eq!(std::fs::read(&path).expect("read"), newer, "not deleted");
        // A broken file is only ignored: the next save replaces it.
        std::fs::write(&path, b"{\"v\":1,\"text\":").expect("write");
        assert_eq!(store.load().expect("load"), None);
        let d = draft();
        store.save(Some(&d)).expect("save over a broken file");
        assert_eq!(store.load().expect("load"), Some(d));
    }
}
