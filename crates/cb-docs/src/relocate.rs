//! Bringing the essays along when they are kept in another folder from now on.

use std::fs;
use std::io::{self, Write as _};
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};

use crate::fsutil;
use crate::library::{Library, MAX_SUFFIX, TRASH_DIR, doc_extension, numbered, split_name};

impl Library {
    /// Moves every essay and everything in the trash to `to`, each into the folder of the same name. Other files stay,
    /// and nothing is ever replaced: where the name is taken by another text the essay gets a number. `moved(old, new)`
    /// is called after each file. Returns how many could not be moved; they are where they were.
    pub fn relocate(&self, to: &Library, mut moved: impl FnMut(&Path, &Path)) -> io::Result<u32> {
        let mut found = Found { skip: to.root(), files: Vec::new(), folders: Vec::new(), left: 0 };
        found.look(self.root(), self.root(), false)?;
        for folder in &found.folders {
            // So that an empty folder comes along too. A failure shows with the first file that belongs into it.
            fs::create_dir_all(to.root().join(folder)).ok();
        }
        for file in &found.files {
            let from = self.root().join(file);
            let dir = to.root().join(file.parent().unwrap_or(Path::new("")));
            match put(&from, &dir) {
                Ok(new) => moved(&from, &new),
                Err(e) => {
                    tracing::error!(%e, file = %from.display(), "an essay could not be moved");
                    found.left += 1;
                }
            }
        }
        for folder in found.folders.iter().rev() {
            // Fails, as it should, when something is left in it.
            fs::remove_dir(self.root().join(folder)).ok();
        }
        Ok(found.left)
    }
}

struct Found<'a> {
    /// The new folder, when it is inside the old one.
    skip: &'a Path,
    /// Below the old folder. A folder comes before those inside it.
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    left: u32,
}

impl Found<'_> {
    /// `all`: every file, not only essays. The trash may hold whole folders.
    fn look(&mut self, root: &Path, dir: &Path, all: bool) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let (path, kind) = (entry.path(), entry.file_type()?);
            let hidden = entry.metadata()?.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0;
            if hidden || kind.is_symlink() || fsutil::same_path(&path, self.skip) {
                continue;
            }
            let Ok(below) = path.strip_prefix(root) else { continue };
            if kind.is_dir() {
                self.folders.push(below.to_path_buf());
                let trash = below.as_os_str().eq_ignore_ascii_case(TRASH_DIR);
                if let Err(e) = self.look(root, &path, all || trash) {
                    tracing::error!(%e, folder = %path.display(), "a folder of essays could not be read");
                    self.left += 1;
                }
            } else if all || doc_extension(&entry.file_name()).is_some() {
                self.files.push(below.to_path_buf());
            }
        }
        Ok(())
    }
}

/// Moves the file `from` into `dir`. Returns its new path.
fn put(from: &Path, dir: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let name = from.file_name().unwrap_or_default().to_string_lossy();
    let (stem, ext) = split_name(&name);
    for n in 1..=MAX_SUFFIX {
        let to = dir.join(numbered(&stem, ext.as_deref(), n));
        let moved = match fsutil::rename_no_replace(from, &to) {
            Err(e) if e.kind() == io::ErrorKind::CrossesDevices => copy(from, &to),
            other => other,
        };
        match moved {
            Ok(()) => return Ok(to),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                // Copied there by hand, or by an earlier attempt that was cut off.
                if to.is_file() && fs::read(&to)? == fsutil::read(from)? {
                    fsutil::remove_file_if_exists(from)?;
                    return Ok(to);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{} has too many files named {name}", dir.display())))
}

/// To another drive: the original goes only once the copy is on the disk and reads the same.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let bytes = fsutil::read(from)?;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let written = (|| {
        file.write_all(&bytes)?;
        if let Ok(changed) = fs::metadata(from).and_then(|m| m.modified()) {
            file.set_modified(changed).ok();
        }
        file.sync_all()?;
        drop(file);
        if fs::read(to)? == bytes { Ok(()) } else { Err(io::Error::other("the copy does not read back the same")) }
    })();
    if let Err(e) = written {
        fs::remove_file(to).ok();
        return Err(e);
    }
    fsutil::remove_file_if_exists(from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn essays_move_and_nothing_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("old"), tmp.path().join("old").join("new"));
        let write = |dir: &Path, name: &str, text: &str| {
            let path = dir.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(&old, "On time.md", "mine");
        write(&old, "Same.md", "same");
        write(&old, "Physics/Gravity.md", "falls");
        write(&old, "Physics/data.csv", "1,2");
        write(&old, ".trash/Gone/notes.csv", "3");
        write(&new, "On time.md", "another");
        write(&new, "Same.md", "same");
        let (from, to) = (Library::open(old.clone()).unwrap(), Library::open(new.clone()).unwrap());
        let mut moved = Vec::new();
        assert_eq!(from.relocate(&to, |_, to| moved.push(to.to_path_buf())).unwrap(), 0);
        let read = |dir: &Path, name: &str| fs::read_to_string(dir.join(name)).unwrap_or_else(|_| "none".into());
        assert_eq!(read(&new, "On time.md"), "another");
        assert_eq!(read(&new, "On time 2.md"), "mine");
        assert_eq!((read(&new, "Same.md"), read(&new, "Same 2.md")), ("same".into(), "none".into()));
        assert_eq!(read(&new, "Physics/Gravity.md"), "falls");
        assert_eq!(read(&new, ".trash/Gone/notes.csv"), "3");
        assert_eq!(read(&old, "Physics/data.csv"), "1,2", "not an essay");
        assert_eq!(read(&old, "On time.md"), "none");
        assert_eq!(moved.len(), 4);
        assert_eq!(from.relocate(&to, |_, _| ()).unwrap(), 0, "nothing left to do");
    }

    #[test]
    fn a_copy_replaces_nothing_and_takes_the_original_away() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a.md"), tmp.path().join("b.md"));
        fs::write(&a, "text").unwrap();
        fs::write(&b, "other").unwrap();
        assert_eq!(copy(&a, &b).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!((fs::read_to_string(&a).unwrap(), fs::read_to_string(&b).unwrap()), ("text".into(), "other".into()));
        fs::remove_file(&b).unwrap();
        copy(&a, &b).unwrap();
        assert_eq!((a.exists(), fs::read_to_string(&b).unwrap()), (false, "text".into()));
    }
}
