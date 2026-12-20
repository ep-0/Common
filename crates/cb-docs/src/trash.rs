//! The library's trash folder seen from inside: what is in it, putting something back, and deleting it for good.

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::fsutil::{self, context, invalid};
use crate::library::{Library, TRASH_DIR, doc_extension};

impl Library {
    /// The documents and folders directly in the trash. A trash folder that does not exist yet is empty.
    pub fn trashed(&self) -> io::Result<Vec<PathBuf>> {
        let dir = self.root().join(TRASH_DIR);
        let list = match fs::read_dir(&dir) {
            Ok(list) => list,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(context(e, format!("could not read {}", dir.display()))),
        };
        let mut found = Vec::new();
        for entry in list {
            let entry = entry.map_err(|e| context(e, format!("could not read {}", dir.display())))?;
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            if is_dir || doc_extension(&entry.file_name()).is_some() {
                found.push(entry.path());
            }
        }
        Ok(found)
    }

    /// Brings `from` back from the trash to `was`, the path it had. Its name gets a number when it is taken there by now,
    /// and it goes to the library folder itself when its old folder is gone. Nothing is overwritten. Returns the new path.
    pub fn put_back(&self, from: &Path, was: &Path) -> io::Result<PathBuf> {
        if !self.in_trash(from) {
            return Err(invalid(format!("{} is not in the trash", from.display())));
        }
        let dir = fsutil::parent(was)
            .ok()
            .filter(|dir| !self.in_trash(dir) && self.require_library_folder(dir).is_ok())
            .unwrap_or_else(|| self.root().to_path_buf());
        let name = if from.is_dir() { was.file_name() } else { was.file_stem() };
        let name = name.ok_or_else(|| invalid(format!("{} has no name", was.display())))?;
        Self::place(from, &dir, &name.to_string_lossy())
    }

    /// Deletes one document or folder in the trash for good. Anything that is not directly in the trash folder is
    /// refused and left alone, and so is everything when that folder is a link to somewhere else. A link in the trash
    /// is removed itself, never what it points to. What is already gone is no error.
    pub fn delete_for_good(&self, p: &Path) -> io::Result<()> {
        let trash = self.root().join(TRASH_DIR);
        let directly = p.file_name().is_some() && p.parent().is_some_and(|dir| fsutil::same_path(dir, &trash));
        if !directly || !self.in_trash(p) {
            return Err(invalid(format!("{} is not in the trash", p.display())));
        }
        match self.require_library_folder(&trash) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        }
        let meta = match fs::symlink_metadata(p) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(context(e, p.display())),
        };
        let gone = if meta.is_dir() {
            fs::remove_dir_all(p)
        } else if meta.file_type().is_symlink() {
            fs::remove_file(p).or_else(|_| fs::remove_dir(p))
        } else {
            fs::remove_file(p)
        };
        gone.map_err(|e| context(e, format!("could not delete {}", p.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, Library) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("essays");
        fs::create_dir_all(root.join("Drafts")).expect("folders");
        let lib = Library::open(root).expect("library");
        (tmp, lib)
    }

    #[test]
    fn only_what_is_in_the_trash_can_be_deleted_for_good() {
        let (tmp, lib) = library();
        let root = lib.root().to_path_buf();
        let (live, outside) = (root.join("live.md"), tmp.path().join("outside.md"));
        for p in [&live, &outside, &root.join("Drafts").join("inner.md"), &root.join("gone.md")] {
            fs::write(p, "words").expect("write");
        }
        let gone = lib.trash(&root.join("gone.md")).expect("trash");
        let folder = lib.trash(&root.join("Drafts")).expect("trash a folder");
        let trash = root.join(TRASH_DIR);
        for p in [
            live.clone(),
            outside.clone(),
            root.clone(),
            trash.clone(),
            trash.join("..").join("live.md"),
            trash.join("..").join("..").join("outside.md"),
            trash.join(".."),
            folder.join("inner.md"),
        ] {
            assert!(lib.delete_for_good(&p).is_err(), "{}", p.display());
        }
        assert!(live.is_file() && outside.is_file() && folder.join("inner.md").is_file() && gone.is_file());

        lib.delete_for_good(&gone).expect("a file");
        lib.delete_for_good(&gone).expect("already gone");
        lib.delete_for_good(&folder).expect("a folder");
        assert_eq!(lib.trashed().expect("list"), Vec::<PathBuf>::new());
        assert!(live.is_file() && outside.is_file());
    }

    #[test]
    fn putting_back_never_overwrites() {
        let (_tmp, lib) = library();
        let was = lib.root().join("Drafts").join("essay.md");
        fs::write(&was, "old").expect("write");
        let first = lib.trash(&was).expect("trash");
        fs::write(&was, "new").expect("write");
        let back = lib.put_back(&first, &was).expect("back");
        assert_eq!(back, lib.root().join("Drafts").join("essay 2.md"));
        assert_eq!(fs::read_to_string(&was).expect("new"), "new");
        assert_eq!(fs::read_to_string(&back).expect("old"), "old");

        // Its folder is gone: it comes back in the library itself, under its own name.
        let again = lib.trash(&was).expect("trash");
        fs::remove_dir_all(lib.root().join("Drafts")).expect("remove");
        assert_eq!(lib.put_back(&again, &was).expect("back"), lib.root().join("essay.md"));
        assert!(lib.put_back(&lib.root().join("essay.md"), &was).is_err(), "not in the trash");
    }
}
