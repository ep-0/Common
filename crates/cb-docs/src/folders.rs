//! Folders in the library: what one holds, and making one again that vanished under an open document.

use std::os::windows::fs::MetadataExt as _;
use std::path::Path;
use std::{fs, io};

use cb_types::FolderContents;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};

use crate::fsutil::{self, context};
use crate::library::{Library, doc_extension, is_cloud_only};

impl Library {
    /// What the folder `dir` holds at any depth, also one in the trash. Whatever [`Library::list`] would not show as a
    /// document is one of the others: before a folder is deleted, the person is told of everything they may not know of.
    /// Links are not followed. Fails when a part of it can't be read.
    pub fn contents(&self, dir: &Path) -> io::Result<FolderContents> {
        self.require_library_folder(dir)?;
        let mut found = FolderContents::default();
        let mut left = vec![(dir.to_path_buf(), true)];
        while let Some((dir, shown)) = left.pop() {
            for entry in fs::read_dir(&dir).map_err(|e| context(e, dir.display()))? {
                let entry = entry.map_err(|e| context(e, dir.display()))?;
                let meta = entry.metadata().map_err(|e| context(e, entry.path().display()))?;
                let name = entry.file_name();
                let hidden = meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0;
                let shown = shown && !hidden;
                if meta.is_dir() {
                    found.folders += 1;
                    left.push((entry.path(), shown && !name.to_string_lossy().starts_with('.')));
                } else if shown && meta.is_file() && doc_extension(&name).is_some() {
                    found.essays += 1;
                } else {
                    found.others += 1;
                }
            }
        }
        Ok(found)
    }

    /// Makes the folder of `file` again when it is gone, so that an open essay can still be saved there. Only inside the
    /// library, and only while that is there: one on a drive that is away is never replaced by an empty folder.
    pub fn remake_folder_of(&self, file: &Path) -> io::Result<()> {
        let dir = fsutil::parent(file)?;
        if !self.holds(&dir) || fs::symlink_metadata(&dir).is_ok() || !fs::metadata(self.root()).is_ok_and(|m| m.is_dir()) {
            return Ok(());
        }
        if let Some(there) = dir.ancestors().find(|a| fs::symlink_metadata(a).is_ok()) {
            self.require_library_folder(there)?;
        }
        fs::create_dir_all(&dir).map_err(|e| context(e, format!("could not create {}", dir.display())))
    }

    /// Whether reading the file at `p` would download it. Opens nothing.
    #[must_use]
    pub fn is_in_the_cloud(&self, p: &Path) -> bool {
        fs::symlink_metadata(p).is_ok_and(|m| is_cloud_only(m.file_attributes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TRASH_DIR;

    #[test]
    fn a_folder_says_everything_it_holds() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("essays");
        let write = |name: &str| {
            let path = root.join(name);
            fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
            fs::write(path, "words").expect("file");
        };
        for name in ["Time/a.md", "Time/Deep/b.txt", "Time/Deep/c.png", "Time/.obsidian/theirs.md", "Time/data.csv", "loose.md"] {
            write(name);
        }
        let lib = Library::open(root.clone()).expect("library");
        let time = root.join("Time");
        let held = FolderContents { folders: 2, essays: 2, others: 3 };
        assert_eq!(lib.contents(&time).expect("read"), held);
        let gone = lib.trash(&time).expect("trash");
        assert!(gone.starts_with(root.join(TRASH_DIR)));
        assert_eq!(lib.contents(&gone).expect("read"), held);
        assert!(lib.contents(&time).is_err(), "not an empty one");
        assert!(lib.contents(tmp.path()).is_err(), "not of theirs");
    }

    #[test]
    fn a_vanished_folder_is_made_again_only_in_a_library_that_is_there() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("essays");
        fs::create_dir_all(&root).expect("folder");
        let lib = Library::open(root.clone()).expect("library");
        lib.remake_folder_of(&root.join("Book").join("Part 1").join("a.md")).expect("made");
        assert!(root.join("Book").join("Part 1").is_dir());
        lib.remake_folder_of(&tmp.path().join("other").join("a.md")).expect("not its own");
        assert!(!tmp.path().join("other").exists());
        fs::rename(&root, tmp.path().join("away")).expect("away");
        lib.remake_folder_of(&root.join("Book").join("a.md")).expect("left alone");
        assert!(!root.exists());
    }
}
