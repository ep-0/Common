//! The library on a real folder: create, rename, move and trash (files and folders with nested files), encoding-
//! preserving reads and atomic writes, and listing without opening any file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use cb_docs::{Library, LibraryNode, TRASH_DIR, TextFormat, content_hash, detect_format, encode};

fn library() -> (tempfile::TempDir, Library) {
    let dir = tempfile::tempdir().expect("temp dir");
    let lib = Library::open(dir.path().to_path_buf()).expect("library");
    (dir, lib)
}

fn names(nodes: &[LibraryNode]) -> Vec<&str> {
    nodes.iter().map(|n| n.name.as_str()).collect()
}

fn find<'a>(nodes: &'a [LibraryNode], name: &str) -> &'a LibraryNode {
    nodes
        .iter()
        .find(|n| n.name == name)
        .unwrap_or_else(|| panic!("{name} not listed in {:?}", names(nodes)))
}

#[test]
fn open_requires_an_existing_folder() {
    let (dir, _lib) = library();
    let missing = dir.path().join("nope");
    assert_eq!(
        Library::open(missing).expect_err("missing").kind(),
        io::ErrorKind::NotFound
    );
    let file = dir.path().join("file.md");
    fs::write(&file, "x").expect("write");
    assert!(Library::open(file).is_err());
}

#[test]
fn create_numbers_names_and_never_overwrites() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    let a = lib.create(&root, "On Anger").expect("create");
    assert_eq!(a, root.join("On Anger.md"));
    fs::write(&a, "kept").expect("write");
    let b = lib.create(&root, "On Anger").expect("create again");
    assert_eq!(b, root.join("On Anger 2.md"));
    assert_eq!(fs::read_to_string(&a).expect("read"), "kept");
    let c = lib.create(&root, "  a/b:c?  ").expect("sanitized");
    assert!(c.starts_with(&root));
    assert!(c.extension().is_some_and(|e| e == "md"));
    let t = lib.create(&root, "plain.txt").expect("txt");
    assert_eq!(t, root.join("plain.txt"));
    assert_eq!(fs::metadata(&t).expect("meta").len(), 0);
}

#[test]
fn folders_with_nested_files_are_created_renamed_moved_and_trashed() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();

    let essays = lib.create_dir(&root, "Essays").expect("create_dir");
    let drafts = lib
        .create_dir(&essays, "Drafts")
        .expect("nested create_dir");
    let doc = lib.create(&drafts, "Fear").expect("doc");
    lib.write_atomic(&doc, "# Fear\n\nWe suffer more in imagination.\n")
        .expect("write");
    assert_eq!(
        lib.create_dir(&root, "Essays").expect_err("exists").kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(
        lib.create_dir(&root, TRASH_DIR).is_err(),
        ".trash is reserved at the root"
    );
    assert!(lib.create_dir(&root, "a<b").is_err());

    // Rename a folder: its files move with it.
    let renamed = lib.rename(&essays, "Writing").expect("rename folder");
    assert_eq!(renamed, root.join("Writing"));
    assert!(!essays.exists());
    let doc = renamed.join("Drafts").join("Fear.md");
    assert!(doc.is_file());
    // Rename a document without an extension: it keeps `.md`.
    let doc = lib.rename(&doc, "Fear and Hope").expect("rename doc");
    assert_eq!(doc, renamed.join("Drafts").join("Fear and Hope.md"));
    // A case-only rename is allowed.
    let doc = lib.rename(&doc, "fear and hope.md").expect("case rename");
    assert_eq!(
        doc.file_name().and_then(|n| n.to_str()),
        Some("fear and hope.md")
    );
    // Renaming onto an existing name is refused.
    let other = lib.create(&renamed.join("Drafts"), "Other").expect("other");
    assert_eq!(
        lib.rename(&other, "fear and hope.md")
            .expect_err("taken")
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(
        lib.rename(&root, "Root").is_err(),
        "the root cannot be renamed"
    );

    // Move the nested folder to the root, then a document back into a folder.
    let drafts = lib
        .move_to(&renamed.join("Drafts"), &root)
        .expect("move folder");
    assert_eq!(drafts, root.join("Drafts"));
    assert!(drafts.join("fear and hope.md").is_file());
    assert!(drafts.join("Other.md").is_file());
    assert!(
        lib.move_to(&drafts, &drafts).is_err(),
        "a folder cannot move into itself"
    );
    let inner = lib.create_dir(&drafts, "Inner").expect("inner");
    assert!(
        lib.move_to(&drafts, &inner).is_err(),
        "a folder cannot move below itself"
    );
    let outside = tempfile::tempdir().expect("outside");
    assert!(
        lib.move_to(&drafts.join("Other.md"), outside.path())
            .is_err()
    );
    let moved = lib
        .move_to(&drafts.join("Other.md"), &renamed)
        .expect("move doc");
    assert_eq!(moved, renamed.join("Other.md"));
    // Moving to the folder it is in already is a no-op.
    assert_eq!(lib.move_to(&moved, &renamed).expect("no-op"), moved);

    // Trash the folder with its nested files, then another folder of the same name.
    let trashed = lib.trash(&drafts).expect("trash folder");
    assert_eq!(trashed, root.join(TRASH_DIR).join("Drafts"));
    assert!(trashed.join("fear and hope.md").is_file());
    assert!(trashed.join("Inner").is_dir());
    assert!(!drafts.exists());
    let again = lib.create_dir(&root, "Drafts").expect("recreate");
    lib.create(&again, "x").expect("nested");
    let trashed2 = lib.trash(&again).expect("trash again");
    assert_eq!(trashed2, root.join(TRASH_DIR).join("Drafts 2"));
    assert!(trashed2.join("x.md").is_file());

    // Documents of the same name are numbered before the extension.
    let one = lib.create(&root, "Note").expect("note");
    assert_eq!(
        lib.trash(&one).expect("trash"),
        root.join(TRASH_DIR).join("Note.md")
    );
    let two = lib.create(&root, "Note").expect("note again");
    assert_eq!(
        lib.trash(&two).expect("trash"),
        root.join(TRASH_DIR).join("Note 2.md")
    );
    // Nothing already in the trash can be trashed again.
    assert!(lib.trash(&trashed2).is_err());

    // The trash is not listed; everything else is.
    let tree = lib.list().expect("list");
    assert_eq!(names(&tree), ["Writing"]);
    let writing = find(&tree, "Writing");
    assert_eq!(names(&writing.children), ["Other.md"]);
}

#[test]
fn bom_and_crlf_survive_a_save() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();

    let crlf = root.join("crlf.md");
    fs::write(&crlf, b"\xEF\xBB\xBFline one\r\nline two\r\n").expect("write");
    let read = lib.read(&crlf).expect("read");
    assert_eq!(read.text, "line one\nline two\n");
    assert_eq!(
        read.format,
        TextFormat {
            bom: true,
            crlf: true
        }
    );
    assert!(!read.lossy);
    lib.write_atomic(&crlf, "line one\nline 2\nline three\n")
        .expect("save");
    assert_eq!(
        fs::read(&crlf).expect("bytes"),
        b"\xEF\xBB\xBFline one\r\nline 2\r\nline three\r\n"
    );

    let plain = root.join("plain.txt");
    fs::write(&plain, "a\nb\n").expect("write");
    lib.write_atomic(&plain, "a\nb\nc\n").expect("save");
    assert_eq!(fs::read(&plain).expect("bytes"), b"a\nb\nc\n");

    // A new file (Save As) is UTF-8 without a BOM, with LF line endings.
    let new = root.join("new.md");
    lib.write_atomic(&new, "x\ny\n").expect("save new");
    assert_eq!(fs::read(&new).expect("bytes"), b"x\ny\n");

    // No temp file is left behind.
    let leftovers: Vec<PathBuf> = fs::read_dir(&root)
        .expect("read_dir")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".cb-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    // encode and detect_format agree with what was written.
    let bytes = fs::read(&crlf).expect("bytes");
    let format = detect_format(&bytes);
    assert_eq!(encode("line one\nline 2\nline three\n", format), bytes);
}

#[test]
fn write_atomic_as_keeps_the_given_format_and_returns_the_hash() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    let format = TextFormat {
        bom: true,
        crlf: true,
    };
    // A new file (Save As) gets the document's format, not the default.
    let p = root.join("copy.md");
    let hash = lib.write_atomic_as(&p, "a\nb\n", format).expect("save");
    let bytes = fs::read(&p).expect("bytes");
    assert_eq!(bytes, b"\xEF\xBB\xBFa\r\nb\r\n");
    assert_eq!(hash, content_hash(&bytes));
    // An existing file in another format is written in the given one (the document's, not the disk's).
    fs::write(&p, b"a\nb\n").expect("outside edit");
    lib.write_atomic_as(&p, "a\nb\nc\n", format).expect("save");
    assert_eq!(fs::read(&p).expect("bytes"), b"\xEF\xBB\xBFa\r\nb\r\nc\r\n");
}

#[test]
fn write_atomic_does_not_save_over_a_file_it_cannot_read() {
    let (_dir, lib) = library();
    let p = lib.root().join("locked.md");
    fs::write(&p, b"\xEF\xBB\xBFkept\r\n").expect("write");
    {
        let _deny = DenyRead::new(&p);
        let e = lib.write_atomic(&p, "replaced\n").expect_err("unreadable");
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}");
    }
    assert_eq!(fs::read(&p).expect("bytes"), b"\xEF\xBB\xBFkept\r\n");
}

#[test]
fn renames_and_moves_never_replace_anything() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    let a = root.join("a.md");
    let b = root.join("b.md");
    fs::write(&a, "a").expect("write");
    fs::write(&b, "b").expect("write");
    let folder = lib.create_dir(&root, "Folder").expect("folder");
    let empty = lib.create_dir(&root, "Empty").expect("folder");

    // A file onto a file, a folder onto a file, a folder onto an empty folder: std::fs::rename would replace each.
    for (from, to_name) in [(&a, "b.md"), (&folder, "b.md"), (&folder, "Empty")] {
        assert_eq!(
            lib.rename(from, to_name).expect_err("taken").kind(),
            io::ErrorKind::AlreadyExists,
            "{} -> {to_name}",
            from.display()
        );
    }
    assert_eq!(fs::read_to_string(&a).expect("a"), "a");
    assert_eq!(fs::read_to_string(&b).expect("b"), "b");
    assert!(folder.is_dir() && empty.is_dir());

    // NTFS keeps `ß` and `ẞ` apart although Rust lowercases both to `ß`: not a case-only rename.
    let small = root.join("stra\u{df}e.md");
    let capital = root.join("stra\u{1E9E}e.md");
    fs::write(&small, "small").expect("write");
    fs::write(&capital, "capital").expect("write");
    assert_eq!(
        lib.rename(&small, "stra\u{1E9E}e.md")
            .expect_err("a different file")
            .kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read_to_string(&small).expect("small"), "small");
    assert_eq!(fs::read_to_string(&capital).expect("capital"), "capital");

    // Case-only renames of files and folders still work.
    let renamed = lib
        .rename(&folder, "FOLDER")
        .expect("case-only folder rename");
    assert_eq!(
        fs::canonicalize(&renamed)
            .expect("canonical")
            .file_name()
            .and_then(|n| n.to_str()),
        Some("FOLDER")
    );

    // A file moved onto a taken name gets a number, a folder stays, and nothing is replaced.
    fs::write(empty.join("a.md"), "other a").expect("write");
    let moved = lib.move_to(&a, &empty).expect("numbered");
    assert_eq!(moved, empty.join("a 2.md"));
    assert_eq!((fs::read_to_string(&moved).expect("a"), a.exists()), ("a".to_owned(), false));
    assert_eq!(
        fs::read_to_string(empty.join("a.md")).expect("other"),
        "other a"
    );
    fs::create_dir(empty.join("Folder")).expect("folder");
    assert_eq!(
        lib.move_to(&renamed, &empty).expect_err("taken").kind(),
        io::ErrorKind::AlreadyExists
    );
    assert!(renamed.is_dir());

    // Trash numbering steps over names that are taken.
    let trash = root.join(TRASH_DIR);
    fs::create_dir(&trash).expect("trash");
    fs::write(trash.join("b.md"), "older b").expect("write");
    assert_eq!(lib.trash(&b).expect("trash"), trash.join("b 2.md"));
    assert_eq!(
        fs::read_to_string(trash.join("b.md")).expect("older"),
        "older b"
    );
}

#[test]
fn a_failed_rename_leaves_no_placeholder() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    let from = root.join("held.md");
    fs::write(&from, "held").expect("write");
    // Held without FILE_SHARE_DELETE, so it cannot be renamed.
    let held = fs::File::options()
        .read(true)
        .share_mode(0x1 | 0x2)
        .open(&from)
        .expect("hold");
    assert!(cb_docs::in_use(&lib.rename(&from, "free").expect_err("held")));
    let inside = lib.create_dir(&root, "Folder").expect("folder");
    assert!(cb_docs::in_use(&lib.move_to(&from, &inside).expect_err("held")));
    assert!(!cb_docs::in_use(&lib.rename(&root.join("missing.md"), "free").expect_err("missing")));
    assert_eq!(fs::read_dir(&inside).expect("list").count(), 0, "no placeholder there either");
    drop(held);
    assert!(
        !root.join("free.md").exists(),
        "the placeholder was removed"
    );
    assert_eq!(fs::read_to_string(&from).expect("from"), "held");
}

#[test]
fn library_operations_stay_inside_the_library() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    let outside = tempfile::tempdir().expect("outside");
    let elsewhere = outside.path().join("essay.md");
    fs::write(&elsewhere, "x").expect("write");
    let invalid = |r: io::Result<PathBuf>| r.expect_err("refused").kind();
    assert_eq!(
        invalid(lib.create(outside.path(), "Essay")),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        invalid(lib.create_dir(outside.path(), "Folder")),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        invalid(lib.rename(&elsewhere, "Renamed")),
        io::ErrorKind::InvalidInput
    );
    assert!(elsewhere.exists());

    // The trash folder itself cannot be renamed or moved (it would reappear in the listing).
    let doc = lib.create(&root, "Gone").expect("doc");
    lib.trash(&doc).expect("trash");
    let sub = lib.create_dir(&root, "Sub").expect("sub");
    let trash = root.join(TRASH_DIR);
    assert_eq!(
        invalid(lib.rename(&trash, "Junk")),
        io::ErrorKind::InvalidInput
    );
    assert_eq!(
        invalid(lib.move_to(&trash, &sub)),
        io::ErrorKind::InvalidInput
    );
    assert!(trash.join("Gone.md").is_file());

    // A junction inside the library could lead anywhere: nothing is created or moved through it.
    let junction = root.join("Elsewhere");
    let made = Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(&junction)
        .arg(outside.path())
        .output()
        .is_ok_and(|o| o.status.success());
    if made {
        let doc = lib.create(&sub, "Stays").expect("doc");
        assert_eq!(
            invalid(lib.move_to(&doc, &junction)),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(
            invalid(lib.create(&junction, "Leak")),
            io::ErrorKind::InvalidInput
        );
        assert!(doc.is_file());
        assert!(!outside.path().join("Stays.md").exists());
        assert!(!outside.path().join("Leak.md").exists());
        fs::remove_dir(&junction).expect("remove the junction only");
    } else {
        eprintln!("mklink /J is unavailable here; the junction check was not exercised");
    }
}

#[test]
fn utf16_is_exact_and_windows_1252_is_lossy() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();

    let text = "Ἀρετή — virtue\r\nsecond line \u{1F600}\r\n";
    let mut le = vec![0xFF, 0xFE];
    le.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    let p = root.join("utf16le.md");
    fs::write(&p, &le).expect("write");
    let read = lib.read(&p).expect("read");
    assert_eq!(read.text, text.replace("\r\n", "\n"));
    assert!(!read.lossy);
    assert_eq!(
        read.format,
        TextFormat {
            bom: true,
            crlf: true
        }
    );

    let mut be = vec![0xFE, 0xFF];
    be.extend(text.encode_utf16().flat_map(u16::to_be_bytes));
    let p = root.join("utf16be.txt");
    fs::write(&p, &be).expect("write");
    let read = lib.read(&p).expect("read");
    assert_eq!(read.text, text.replace("\r\n", "\n"));
    assert!(!read.lossy);

    // "café “quoted” – 1252" in Windows-1252.
    let p = root.join("cp1252.txt");
    fs::write(&p, b"caf\xE9 \x93quoted\x94 \x96 1252\n").expect("write");
    let read = lib.read(&p).expect("read");
    assert!(read.lossy);
    assert_eq!(read.text, "café \u{201C}quoted\u{201D} \u{2013} 1252\n");

    assert_eq!(
        lib.read(&root.join("missing.md"))
            .expect_err("missing")
            .kind(),
        io::ErrorKind::NotFound
    );
    assert!(lib.read(&root).is_err(), "a folder is not a document");
}

/// Denies reading a file's data to everyone (and restores the ACL on drop).
struct DenyRead(PathBuf);

impl DenyRead {
    fn new(path: &Path) -> DenyRead {
        let status = Command::new("icacls")
            .arg(path)
            .arg("/deny")
            .arg("*S-1-1-0:(RD)")
            .output()
            .expect("icacls runs");
        assert!(
            status.status.success(),
            "icacls /deny failed: {}",
            String::from_utf8_lossy(&status.stdout)
        );
        DenyRead(path.to_path_buf())
    }
}

impl Drop for DenyRead {
    fn drop(&mut self) {
        let _ = Command::new("icacls").arg(&self.0).arg("/reset").output();
    }
}

/// Sets the offline attribute, which marks content that is not on this PC (like a cloud placeholder).
fn set_offline(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
    let ok = Command::new("attrib")
        .arg("+O")
        .arg(path)
        .output()
        .is_ok_and(|o| o.status.success());
    ok && fs::metadata(path).is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_OFFLINE != 0)
}

#[test]
fn list_never_opens_a_file() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    let notes = lib.create_dir(&root, "Notes").expect("folder");
    let files = [
        root.join("essay.md"),
        root.join("Letters.markdown"),
        root.join("plain.txt"),
        notes.join("inner.md"),
        root.join("picture.png"),
    ];
    for f in &files {
        fs::write(f, "content").expect("write");
    }
    let cloud = root.join("cloud.md");
    fs::write(&cloud, "in the cloud").expect("write");
    let offline = set_offline(&cloud);

    // With every file unreadable, listing still works: it never opens one.
    let _guards: Vec<DenyRead> = files
        .iter()
        .chain([&cloud])
        .map(|f| DenyRead::new(f))
        .collect();
    assert!(
        fs::read(&files[0]).is_err(),
        "the ACL must make the file unreadable for this test to mean anything"
    );
    let tree = lib.list().expect("list");
    assert_eq!(
        names(&tree),
        [
            "Notes",
            "cloud.md",
            "essay.md",
            "Letters.markdown",
            "plain.txt"
        ]
    );
    assert_eq!(names(&find(&tree, "Notes").children), ["inner.md"]);
    assert!(!find(&tree, "essay.md").cloud_only);
    assert_eq!(find(&tree, "cloud.md").cloud_only, offline);
    if !offline {
        eprintln!("attrib +O is unavailable here; cloud_only from real attributes was not checked");
    }
    let txt = find(&tree, "plain.txt");
    assert!(!txt.is_dir);
    assert_eq!(txt.path, root.join("plain.txt"));
}

#[test]
fn hidden_files_and_the_trash_are_not_listed() {
    let (_dir, lib) = library();
    let root = lib.root().to_path_buf();
    fs::write(root.join("shown.md"), "x").expect("write");
    let hidden = root.join("hidden.md");
    fs::write(&hidden, "x").expect("write");
    let hid = Command::new("attrib")
        .arg("+H")
        .arg(&hidden)
        .output()
        .is_ok_and(|o| o.status.success());
    fs::write(root.join("essay.md.cb-tmp"), "x").expect("write");
    let doc = lib.create(&root, "gone").expect("doc");
    lib.trash(&doc).expect("trash");
    let tree = lib.list().expect("list");
    if hid {
        assert_eq!(names(&tree), ["shown.md"]);
    } else {
        assert!(names(&tree).contains(&"shown.md"));
    }
}
