//! The essay library: a folder tree of `.md`, `.markdown` and `.txt` files (default `Documents\Common`, §5.2).
//!
//! The library is often inside OneDrive with Files-On-Demand, where reading a cloud-only file downloads it. Listing
//! therefore uses directory entries and their attributes only ([`Library::list`]); file contents are read only for a
//! document the user opens ([`Library::read`]).

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::fs::{FileTypeExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};

use cb_settings::fsx;
use cb_types::title::{file_stem_for, is_device_name, is_forbidden_in_names};
use cb_types::{Timestamp, natural_cmp};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_SYSTEM,
};

use crate::encoding::{self, TextFormat};
use crate::fsutil::{self, context, invalid};

/// The folder under the library root that [`Library::trash`] moves documents and folders into. [`Library::list`]
/// never shows it.
pub const TRASH_DIR: &str = ".trash";

/// File extensions (lowercase, without the dot) that [`Library::list`] shows and Open accepts.
pub const DOC_EXTENSIONS: [&str; 3] = ["md", "markdown", "txt"];

/// Folders nested deeper than this below the root are listed without their contents (a guard against pathological
/// trees; links and junctions are never followed, so there are no cycles).
const MAX_DEPTH: usize = 32;

/// After this many files and folders no further folder is looked into: somebody chose a whole drive.
const MAX_ENTRIES: usize = 20_000;

/// How many numbered names (`<title> 2.md`, ...) [`Library::create`] and [`Library::trash`] try.
pub(crate) const MAX_SUFFIX: u32 = 9_999;

/// A handle on the library folder. Cheap to clone; holds only the root path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    root: PathBuf,
}

impl Library {
    /// Opens the library rooted at `root`, which must be an existing folder. A missing folder is reported
    /// (`NotFound`), never created: a configured library on a missing drive or share must not be papered over with an
    /// empty folder (the default library is created by `AppDirs::ensure`).
    pub fn open(root: PathBuf) -> io::Result<Self> {
        let meta = fs::metadata(&root).map_err(|e| {
            context(
                e,
                format!("the library folder {} cannot be opened", root.display()),
            )
        })?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("the library {} is not a folder", root.display()),
            ));
        }
        Ok(Self { root })
    }

    /// The library root, as given to [`Library::open`].
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The tree below the root (the root's children, recursively).
    ///
    /// read_dir + DirEntry::file_type + metadata attributes only (.md, .markdown, .txt and folders; `.trash` hidden).
    /// NEVER opens a file: on OneDrive Files-On-Demand any read would download it. `cloud_only` comes from
    /// `file_attributes()` (`FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`).
    ///
    /// On Windows `DirEntry::file_type` and `DirEntry::metadata` come from the directory listing itself
    /// (FindNextFileW data), so no file or folder is opened except the folders being listed. Also hidden: entries
    /// with the Windows hidden or system attribute, folders whose name starts with a dot (other programs keep their own
    /// things there), and links and junctions to folders (never followed). Folders come first, then documents, each in
    /// natural order. A subfolder that cannot be listed is [`LibraryNode::unread`] (logged); only a failure to list the
    /// root is an error.
    pub fn list(&self) -> io::Result<Vec<LibraryNode>> {
        list_tree(&StdLister, &self.root, false)
    }

    /// [`Library::list`] with the folders whose name starts with a dot, for a backup, which leaves no essay out.
    pub fn list_all(&self) -> io::Result<Vec<LibraryNode>> {
        list_tree(&StdLister, &self.root, true)
    }

    /// UTF-8 (BOM kept in [`TextFormat`]), UTF-16 with a BOM decoded exactly; anything else is decoded lossily and
    /// marked `lossy` (the editor then opens it read-only, §2.1). Works for any path, inside the library or not.
    ///
    /// The text has LF line breaks and no BOM; [`ReadText::format`] records both so a save restores them (any other
    /// CR, such as the stray one of a CR CR LF line, stays in the text and is saved back as it was). Bytes that are not
    /// UTF-8 are decoded as Windows-1252 (or as UTF-8 with U+FFFD when they look like damaged UTF-8), so the read-only
    /// view is readable. Also `lossy`: UTF-16 without a BOM (decoded, but a save would write UTF-8) and BOM-less UTF-8
    /// holding NUL characters (a damaged file).
    pub fn read(&self, p: &Path) -> io::Result<ReadText> {
        if p.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                format!("{} is a folder, not a document", p.display()),
            ));
        }
        let bytes =
            fsutil::read(p).map_err(|e| context(e, format!("could not read {}", p.display())))?;
        let decoded = encoding::decode(&bytes);
        Ok(ReadText {
            text: decoded.text,
            format: encoding::detect_format(&bytes),
            lossy: decoded.lossy,
        })
    }

    /// `cb_settings::fsx::atomic_write` (temp + ReplaceFileW/MoveFileExW with sharing-violation retry). Works for any
    /// path, including Save As targets outside the library. BOM and CRLF are preserved on save (§2.1).
    ///
    /// The format is detected again from the file now at `p` (read whole, as [`Library::read`] does; the file is open
    /// in the editor, so it is local), or UTF-8 without a BOM and with LF line endings for a new file. A UTF-16 file
    /// is therefore saved as UTF-8 with a BOM. A file that exists but cannot be read is not saved over (the error is
    /// returned), so its encoding is never changed silently.
    ///
    /// Prefer [`Library::write_atomic_as`] with the [`ReadText::format`] kept since the document was opened: it is
    /// right for Save As too (a new file has no format to detect), it does not pick up line endings another program
    /// changed meanwhile, and it returns the hash of the bytes written. A caller of this function that needs
    /// `last_saved_hash` must hash the file as written (`content_hash(&fs::read(p)?)`), not
    /// `encode(text, format_at_open)`.
    pub fn write_atomic(&self, p: &Path, text: &str) -> io::Result<()> {
        let format = existing_format(p)?;
        fsx::atomic_write(p, &encoding::encode(text, format))
            .map_err(|e| context(e, format!("could not save {}", p.display())))
    }

    /// Saves `text` to `p` in `format` (`encode(text, format)` through `cb_settings::fsx::atomic_write`) and returns
    /// [`crate::content_hash`] of the exact bytes written: the `last_saved_hash` for [`crate::external_change`].
    ///
    /// The save path for open documents: cb-core keeps each document's [`ReadText::format`] from open time (the
    /// default format for a new document) and passes it on Save and Save As, so a Save As copy keeps the BOM and line
    /// endings, and a "Keep mine" save after another program changed the line endings writes the document's own
    /// format. Works for any path. Additive (§4.15 has only `write_atomic`).
    pub fn write_atomic_as(&self, p: &Path, text: &str, format: TextFormat) -> io::Result<u64> {
        let bytes = encoding::encode(text, format);
        fsx::atomic_write(p, &bytes)
            .map_err(|e| context(e, format!("could not save {}", p.display())))?;
        Ok(crate::external::content_hash(&bytes))
    }

    /// Creates an empty document in `dir` with a unique name: `<title>.md`, `<title> 2.md`, ... Returns its path.
    ///
    /// The title is made into a valid Windows file name (characters Windows forbids are replaced or dropped, runs of
    /// whitespace collapsed, trailing dots and spaces trimmed, at most 100 characters, reserved device names such as
    /// `CON` suffixed with `_`, "Untitled" when nothing is left). A title that already ends in `.md`, `.markdown` or
    /// `.txt` keeps that extension. The file is created with `create_new`, so a name is never taken twice. `dir` must
    /// be the library root or a folder inside it (not reached through a link or junction).
    pub fn create(&self, dir: &Path, title: &str) -> io::Result<PathBuf> {
        self.require_library_folder(dir)?;
        let (stem, ext) = file_name_for_title(title);
        for n in 1..=MAX_SUFFIX {
            let name = numbered(&stem, Some(&ext), n);
            let path = dir.join(&name);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(context(e, format!("could not create {}", path.display())));
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "{} already has {MAX_SUFFIX} documents named \"{stem}\"",
                dir.display()
            ),
        ))
    }

    /// Creates the folder `name` in `parent`. Returns its path.
    ///
    /// `name` (trimmed) must be a valid Windows file name; an existing file or folder of that name is an
    /// `AlreadyExists` error. `.trash` is reserved at the library root. `parent` must be the library root or a folder
    /// inside it (not reached through a link or junction).
    pub fn create_dir(&self, parent: &Path, name: &str) -> io::Result<PathBuf> {
        let name = valid_name(name)?;
        self.refuse_trash_name(parent, name)?;
        self.require_library_folder(parent)?;
        let path = parent.join(name);
        fs::create_dir(&path)
            .map_err(|e| context(e, format!("could not create the folder {}", path.display())))?;
        Ok(path)
    }

    /// Renames a file or folder within its directory. Returns the new path.
    ///
    /// `to_name` (trimmed) must be a valid Windows file name. Renaming a document to a name without a document
    /// extension keeps its extension (`essay.md` renamed to `Draft` becomes `Draft.md`), so it stays in the library.
    /// An existing file or folder of the new name is an `AlreadyExists` error (nothing is replaced, even when it
    /// appears while the rename runs); a change of case only is allowed. `from` must be inside the library; the root
    /// and its trash folder cannot be renamed.
    pub fn rename(&self, from: &Path, to_name: &str) -> io::Result<PathBuf> {
        let name = valid_name(to_name)?;
        if fsutil::same_path(from, &self.root) {
            return Err(invalid("the library folder itself cannot be renamed here"));
        }
        self.require_inside(from)?;
        self.refuse_trash_folder(from)?;
        let meta = fs::symlink_metadata(from).map_err(|e| context(e, from.display()))?;
        let parent = fsutil::parent(from)?;
        let mut name = name.to_owned();
        if !meta.is_dir()
            && let Some(ext) = doc_extension(from.as_os_str())
            && doc_extension(OsStr::new(&name)).is_none()
        {
            name = format!("{name}.{ext}");
        }
        self.refuse_trash_name(&parent, &name)?;
        let to = parent.join(&name);
        if to == from {
            return Ok(to);
        }
        fsutil::rename_no_replace(from, &to).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                e
            } else {
                context(e, format!("could not rename {} to {name}", from.display()))
            }
        })?;
        Ok(to)
    }

    /// Renames a document to what `title` makes of a file name, as [`Library::create`] does: characters Windows forbids
    /// are replaced or dropped, and a name that is taken gets a number. Its folder and its extension stay. Returns the
    /// new path. A folder is renamed as [`Library::rename`] does.
    pub fn retitle(&self, from: &Path, title: &str) -> io::Result<PathBuf> {
        let meta = fs::symlink_metadata(from).map_err(|e| context(e, from.display()))?;
        if meta.is_dir() {
            return self.rename(from, title);
        }
        if title.trim().is_empty() {
            return Err(invalid("a name cannot be empty"));
        }
        self.require_inside(from)?;
        let parent = fsutil::parent(from)?;
        let (stem, _) = file_name_for_title(title);
        Self::place(from, &parent, &stem)
    }

    /// Whether `p` lies in the library.
    #[must_use]
    pub fn holds(&self, p: &Path) -> bool {
        fsutil::is_within(p, &self.root)
    }

    /// Whether `p` lies in the library's trash.
    #[must_use]
    pub fn in_trash(&self, p: &Path) -> bool {
        fsutil::is_within(p, &self.root.join(TRASH_DIR))
    }

    /// Moves `from` to `dir\stem.ext`, or `stem 2.ext`, ... when that is taken. The extension stays.
    pub(crate) fn place(from: &Path, dir: &Path, stem: &str) -> io::Result<PathBuf> {
        let ext = (!from.is_dir())
            .then(|| from.extension())
            .flatten()
            .map(|e| e.to_string_lossy().into_owned());
        for n in 1..=MAX_SUFFIX {
            let to = dir.join(numbered(stem, ext.as_deref(), n));
            if to == from {
                return Ok(to);
            }
            match fsutil::rename_no_replace(from, &to) {
                Ok(()) => return Ok(to),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(context(
                        e,
                        format!("could not rename {} to {}", from.display(), to.display()),
                    ));
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already has {MAX_SUFFIX} documents named \"{stem}\"", dir.display()),
        ))
    }

    /// Moves a file or folder into `to_dir`, which must be the library root or a folder inside it (not reached through
    /// a link or junction). Returns the new path.
    ///
    /// `from` must be inside the library too (not the root, not its trash folder), and a folder cannot move into
    /// itself or a folder below it. Moving to the folder it is already in returns `from` unchanged. Nothing is replaced,
    /// even when it appears while the move runs: where the name is taken in `to_dir` a file gets a number, and a folder
    /// stays where it is, with an `AlreadyExists` error.
    pub fn move_to(&self, from: &Path, to_dir: &Path) -> io::Result<PathBuf> {
        self.require_inside(from)?;
        self.refuse_trash_folder(from)?;
        self.require_library_folder(to_dir)?;
        let meta = fs::symlink_metadata(from).map_err(|e| context(e, from.display()))?;
        let dir_meta = fs::metadata(to_dir).map_err(|e| context(e, to_dir.display()))?;
        if !dir_meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!("{} is not a folder", to_dir.display()),
            ));
        }
        if fsutil::same_path(to_dir, from) || fsutil::is_within(to_dir, from) {
            return Err(invalid(format!(
                "{} cannot be moved into itself",
                from.display()
            )));
        }
        let parent = fsutil::parent(from)?;
        if fsutil::same_path(&parent, to_dir) {
            return Ok(from.to_path_buf());
        }
        let name = from
            .file_name()
            .ok_or_else(|| invalid(format!("{} has no name", from.display())))?;
        self.refuse_trash_name(to_dir, &name.to_string_lossy())?;
        if !meta.is_dir() {
            let (stem, _) = split_name(&name.to_string_lossy());
            return Self::place(from, to_dir, &stem);
        }
        let to = to_dir.join(name);
        fsutil::rename_no_replace(from, &to).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                e
            } else {
                context(
                    e,
                    format!("could not move {} to {}", from.display(), to_dir.display()),
                )
            }
        })?;
        Ok(to)
    }

    /// Moves a file or folder into `<root>\.trash\`, de-duplicating the name. Returns the new path.
    ///
    /// `p` must be inside the library and not already in the trash. The trash folder is created when needed. A name
    /// already in the trash gets a number: `essay.md`, `essay 2.md`, ...; `Notes`, `Notes 2`, ...
    pub fn trash(&self, p: &Path) -> io::Result<PathBuf> {
        self.require_inside(p)?;
        let trash = self.root.join(TRASH_DIR);
        if fsutil::same_path(p, &trash) || fsutil::is_within(p, &trash) {
            return Err(invalid(format!("{} is already in the trash", p.display())));
        }
        let meta = fs::symlink_metadata(p).map_err(|e| context(e, p.display()))?;
        fs::create_dir_all(&trash)
            .map_err(|e| context(e, format!("could not create {}", trash.display())))?;
        let name = p
            .file_name()
            .ok_or_else(|| invalid(format!("{} has no name", p.display())))?;
        let (stem, ext) = if meta.is_dir() {
            (name.to_string_lossy().into_owned(), None)
        } else {
            split_name(&name.to_string_lossy())
        };
        for n in 1..=MAX_SUFFIX {
            let to = trash.join(numbered(&stem, ext.as_deref(), n));
            match fsutil::rename_no_replace(p, &to) {
                Ok(()) => return Ok(to),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => {
                    return Err(context(
                        e,
                        format!("could not move {} to the trash", p.display()),
                    ));
                }
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "the trash already holds {MAX_SUFFIX} items named {}",
                name.to_string_lossy()
            ),
        ))
    }

    /// `InvalidInput` unless `p` is strictly inside the library root.
    fn require_inside(&self, p: &Path) -> io::Result<()> {
        if fsutil::is_within(p, &self.root) {
            Ok(())
        } else {
            Err(invalid(format!(
                "{} is not inside the library {}",
                p.display(),
                self.root.display()
            )))
        }
    }

    /// `InvalidInput` unless `dir` is the library root or a folder inside it whose path below the root has no link or
    /// junction (one could lead anywhere, so files would leave the library). Folders on the way that cannot be
    /// examined are errors too (a missing one is `NotFound`).
    pub(crate) fn require_library_folder(&self, dir: &Path) -> io::Result<()> {
        if fsutil::same_path(dir, &self.root) {
            return Ok(());
        }
        self.require_inside(dir)?;
        let absolute = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
        for folder in absolute
            .ancestors()
            .take_while(|a| fsutil::is_within(a, &self.root))
        {
            let meta = fs::symlink_metadata(folder).map_err(|e| context(e, folder.display()))?;
            if meta.file_type().is_symlink() {
                return Err(invalid(format!(
                    "{} is a link to another folder; items cannot be put there",
                    folder.display()
                )));
            }
        }
        Ok(())
    }

    /// `InvalidInput` when `p` is the library's trash folder itself.
    fn refuse_trash_folder(&self, p: &Path) -> io::Result<()> {
        if fsutil::same_path(p, &self.root.join(TRASH_DIR)) {
            Err(invalid(format!(
                "\"{TRASH_DIR}\" is the library's trash; it cannot be renamed or moved"
            )))
        } else {
            Ok(())
        }
    }

    /// `InvalidInput` when `name` would be the trash folder at the library root.
    fn refuse_trash_name(&self, dir: &Path, name: &str) -> io::Result<()> {
        if name.eq_ignore_ascii_case(TRASH_DIR) && fsutil::same_path(dir, &self.root) {
            Err(invalid(format!(
                "\"{TRASH_DIR}\" is reserved for the library's trash"
            )))
        } else {
            Ok(())
        }
    }
}

/// One folder or document in the library tree, built from directory entries and attributes only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryNode {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    /// `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` (OneDrive Files-On-Demand: the content is not on this PC).
    pub cloud_only: bool,
    /// A folder that could not be read: nobody knows what is in it. It is not an empty one.
    pub unread: bool,
    /// A folder that holds files, but no document at any depth.
    pub only_other_files: bool,
    /// When the file was last written, by the listing.
    pub modified: Option<Timestamp>,
    /// The size of the file, by the listing.
    pub bytes: u64,
    /// Empty for documents.
    pub children: Vec<LibraryNode>,
}

/// A decoded document and the encoding facts to preserve when it is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadText {
    pub text: String,
    pub format: TextFormat,
    /// The bytes were neither UTF-8 nor UTF-16 with a BOM (or were UTF-16 without one, or BOM-less UTF-8 with NUL
    /// characters), so saving `text` would not give the file back: the editor opens it read-only and offers "Save a
    /// UTF-8 copy...".
    pub lossy: bool,
}

/// The format of the file already at `p` (all of it, as [`Library::read`] detects it), or the default for a missing
/// file. A file that exists but cannot be read is an error.
fn existing_format(p: &Path) -> io::Result<TextFormat> {
    match fsutil::read(p) {
        Ok(bytes) => Ok(encoding::detect_format(&bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(TextFormat::default()),
        Err(e) => Err(context(
            e,
            format!(
                "could not read {} to keep its encoding and line endings; it was not saved",
                p.display()
            ),
        )),
    }
}

// ---- listing ---------------------------------------------------------------------------------------------------

/// What a directory listing says about one entry, without opening it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawEntry {
    pub(crate) name: OsString,
    pub(crate) kind: RawKind,
    /// `FILE_ATTRIBUTE_*` bits from the listing.
    pub(crate) attributes: u32,
    pub(crate) modified: Option<Timestamp>,
    pub(crate) bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RawKind {
    Dir,
    /// A file, or a link to a file.
    File,
    /// A link or junction to a folder (never followed), or anything else.
    Other,
}

/// Lists one folder. The only file-system access [`list_tree`] makes, so a test shim can count it and prove that
/// nothing else is touched.
pub(crate) trait DirLister {
    fn list_dir(&self, dir: &Path) -> io::Result<Vec<RawEntry>>;
}

/// `fs::read_dir` with each entry's type and attributes taken from the listing (FindNextFileW data on Windows).
pub(crate) struct StdLister;

impl DirLister for StdLister {
    fn list_dir(&self, dir: &Path) -> io::Result<Vec<RawEntry>> {
        let mut out = Vec::new();
        for entry in fs::read_dir(dir)? {
            // A list that breaks off is not the whole folder: what is missing from it would count as gone.
            let entry = entry?;
            // Both come from the find data already in `entry`: no open, no extra system call.
            let (file_type, meta) = match (entry.file_type(), entry.metadata()) {
                (Ok(t), Ok(m)) => (t, m),
                (Err(e), _) | (_, Err(e)) => return Err(e),
            };
            let kind = if file_type.is_dir() {
                RawKind::Dir
            } else if file_type.is_file() || file_type.is_symlink_file() {
                RawKind::File
            } else {
                RawKind::Other
            };
            out.push(RawEntry {
                name: entry.file_name(),
                kind,
                attributes: meta.file_attributes(),
                modified: meta.modified().ok().and_then(|at| Timestamp::try_from(at).ok()),
                bytes: meta.len(),
            });
        }
        Ok(out)
    }
}

/// The library tree below `root`, using only `lister`. `dots`: also the folders whose name starts with a dot.
pub(crate) fn list_tree(lister: &dyn DirLister, root: &Path, dots: bool) -> io::Result<Vec<LibraryNode>> {
    let entries = lister
        .list_dir(root)
        .map_err(|e| context(e, format!("could not list the library {}", root.display())))?;
    let mut walk = Walk { lister, dots, seen: 0 };
    Ok(walk.level(root, entries, 0).0)
}

/// A listing under way.
struct Walk<'a> {
    lister: &'a dyn DirLister,
    dots: bool,
    /// How many files and folders there were so far.
    seen: usize,
}

/// What was found in a folder and the folders in it.
#[derive(Clone, Copy, Default)]
struct Holds {
    documents: bool,
    others: bool,
}

impl Walk<'_> {
    fn level(&mut self, dir: &Path, entries: Vec<RawEntry>, depth: usize) -> (Vec<LibraryNode>, Holds) {
        let mut nodes = Vec::new();
        let mut holds = Holds::default();
        self.seen += entries.len();
        for entry in entries {
            if entry.attributes & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0 {
                continue;
            }
            let name = entry.name.to_string_lossy().into_owned();
            let path = dir.join(&entry.name);
            match entry.kind {
                RawKind::Dir => {
                    let is_trash = depth == 0 && name.eq_ignore_ascii_case(TRASH_DIR);
                    if is_trash || (name.starts_with('.') && !self.dots) {
                        continue;
                    }
                    let inside = self.folder(&path, depth + 1);
                    let unread = inside.is_none();
                    // Of a folder that can't be read nobody can say that it has no essay in it.
                    let (children, inner) = inside.unwrap_or((Vec::new(), Holds { documents: true, others: false }));
                    holds.documents |= inner.documents;
                    holds.others |= inner.others;
                    nodes.push(LibraryNode {
                        path,
                        name,
                        is_dir: true,
                        cloud_only: is_cloud_only(entry.attributes),
                        unread,
                        only_other_files: inner.others && !inner.documents,
                        modified: entry.modified,
                        bytes: 0,
                        children,
                    });
                }
                RawKind::File if doc_extension(&entry.name).is_some() => {
                    holds.documents = true;
                    nodes.push(LibraryNode {
                        path,
                        name,
                        is_dir: false,
                        cloud_only: is_cloud_only(entry.attributes),
                        unread: false,
                        only_other_files: false,
                        modified: entry.modified,
                        bytes: entry.bytes,
                        children: Vec::new(),
                    });
                }
                RawKind::File => holds.others = true,
                RawKind::Other => {}
            }
        }
        nodes.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| natural_cmp(&a.name, &b.name)));
        (nodes, holds)
    }

    /// What is in the folder at `path`; `None` when it was not read.
    fn folder(&mut self, path: &Path, depth: usize) -> Option<(Vec<LibraryNode>, Holds)> {
        if depth >= MAX_DEPTH || self.seen >= MAX_ENTRIES {
            tracing::warn!(folder = %path.display(), seen = self.seen, "library folder nested too deeply, or too many files; not listed");
            return None;
        }
        match self.lister.list_dir(path) {
            Ok(entries) => Some(self.level(path, entries, depth)),
            Err(e) => {
                tracing::warn!(folder = %path.display(), error = %e, "could not list a library folder");
                None
            }
        }
    }
}

/// The content is not on this PC: reading it would recall (download) it. `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` is
/// what OneDrive sets on cloud-only files; `RECALL_ON_OPEN` (a folder whose listing is remote) and `OFFLINE` (data
/// moved to remote storage) mean the same for this purpose.
pub(crate) fn is_cloud_only(attributes: u32) -> bool {
    attributes
        & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_OFFLINE)
        != 0
}

/// The document extension of `name` (as written, without the dot), if it has one of [`DOC_EXTENSIONS`].
pub(crate) fn doc_extension(name: &OsStr) -> Option<String> {
    let ext = Path::new(name).extension()?.to_str()?;
    DOC_EXTENSIONS
        .iter()
        .any(|d| d.eq_ignore_ascii_case(ext))
        .then(|| ext.to_owned())
}

// ---- names -----------------------------------------------------------------------------------------------------

/// `name` trimmed, if it is a valid Windows file name; otherwise an `InvalidInput` error that says why.
fn valid_name(name: &str) -> io::Result<&str> {
    let name = name.trim();
    let bad = |why: &str| invalid(format!("\"{name}\" cannot be used as a name: {why}"));
    if name.is_empty() {
        return Err(invalid("a name cannot be empty"));
    }
    if name == "." || name == ".." {
        return Err(bad("it is reserved"));
    }
    if let Some(c) = name.chars().find(|&c| is_forbidden_in_names(c)) {
        return Err(if c.is_control() {
            bad("it contains a control character")
        } else {
            bad(&format!("Windows does not allow {c} in names"))
        });
    }
    if name.ends_with('.') {
        return Err(bad("Windows does not allow a name to end with a dot"));
    }
    if is_device_name(name) {
        return Err(bad("Windows reserves it for a device"));
    }
    if name.encode_utf16().count() > 255 {
        return Err(bad("it is longer than 255 characters"));
    }
    Ok(name)
}

/// The (stem, extension) of the document file [`Library::create`] makes for `title`.
fn file_name_for_title(title: &str) -> (String, String) {
    let title = title.trim();
    match doc_extension(OsStr::new(title)) {
        Some(ext) => (file_stem_for(&title[..title.len() - ext.len() - 1]), ext),
        None => (file_stem_for(title), "md".to_owned()),
    }
}

/// `name` split into (stem, Some(extension)) at its last dot, or (name, None) when it has no extension.
pub(crate) fn split_name(name: &str) -> (String, Option<String>) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() => {
            (stem.to_owned(), Some(ext.to_owned()))
        }
        _ => (name.to_owned(), None),
    }
}

/// `stem.ext` for n = 1, `stem n.ext` after that.
pub(crate) fn numbered(stem: &str, ext: Option<&str>, n: u32) -> String {
    let base = if n == 1 {
        stem.to_owned()
    } else {
        format!("{stem} {n}")
    };
    match ext {
        Some(ext) => format!("{base}.{ext}"),
        None => base,
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    use super::*;

    /// An in-memory folder tree: folder path -> entries. Records every folder listed.
    #[derive(Default)]
    struct FakeLister {
        dirs: BTreeMap<PathBuf, Vec<RawEntry>>,
        listed: RefCell<Vec<PathBuf>>,
    }

    impl FakeLister {
        fn dir(mut self, path: &str, entries: &[(&str, RawKind, u32)]) -> Self {
            self.dirs.insert(
                PathBuf::from(path),
                entries
                    .iter()
                    .map(|&(name, kind, attributes)| RawEntry {
                        name: name.into(),
                        kind,
                        attributes,
                        modified: None,
                        bytes: 0,
                    })
                    .collect(),
            );
            self
        }
    }

    impl DirLister for FakeLister {
        fn list_dir(&self, dir: &Path) -> io::Result<Vec<RawEntry>> {
            self.listed.borrow_mut().push(dir.to_path_buf());
            self.dirs
                .get(dir)
                .cloned()
                .ok_or_else(|| io::Error::from(io::ErrorKind::PermissionDenied))
        }
    }

    fn names(nodes: &[LibraryNode]) -> Vec<&str> {
        nodes.iter().map(|n| n.name.as_str()).collect()
    }

    #[test]
    fn tree_logic_on_a_fake_listing() {
        const RECALL: u32 = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
        let lister = FakeLister::default()
            .dir(
                r"L",
                &[
                    ("zeta.md", RawKind::File, 0),
                    ("Alpha.MARKDOWN", RawKind::File, RECALL),
                    ("notes.txt", RawKind::File, 0),
                    ("image.png", RawKind::File, 0),
                    ("essay.md.cb-tmp", RawKind::File, 0),
                    (".trash", RawKind::Dir, 0),
                    ("hidden.md", RawKind::File, FILE_ATTRIBUTE_HIDDEN),
                    ("desktop.md", RawKind::File, FILE_ATTRIBUTE_SYSTEM),
                    ("link-to-dir", RawKind::Other, 0),
                    ("Drafts", RawKind::Dir, 0),
                    ("broken", RawKind::Dir, 0),
                    ("photos 10", RawKind::Dir, 0),
                    ("photos 9", RawKind::Dir, 0),
                    ("cloud", RawKind::Dir, FILE_ATTRIBUTE_RECALL_ON_OPEN),
                ],
            )
            .dir(
                r"L\Drafts",
                &[(".obsidian", RawKind::Dir, 0), ("b.md", RawKind::File, 0), ("c.png", RawKind::File, 0)],
            )
            .dir(r"L\Drafts\.obsidian", &[("theirs.md", RawKind::File, 0)])
            .dir(r"L\cloud", &[("far.md", RawKind::File, RECALL)])
            .dir(r"L\photos 10", &[("a.png", RawKind::File, 0)])
            .dir(r"L\photos 9", &[("desktop.ini", RawKind::File, FILE_ATTRIBUTE_HIDDEN)]);
        let tree = list_tree(&lister, Path::new("L"), false).expect("listed");
        assert_eq!(
            names(&tree),
            [
                "broken",
                "cloud",
                "Drafts",
                "photos 9",
                "photos 10",
                "Alpha.MARKDOWN",
                "notes.txt",
                "zeta.md"
            ]
        );
        let alpha = &tree[5];
        assert!(alpha.cloud_only && !alpha.is_dir);
        assert_eq!(alpha.path, Path::new(r"L\Alpha.MARKDOWN"));
        assert_eq!(names(&tree[2].children), ["b.md"]);
        assert!(tree[1].cloud_only);
        assert!(tree[1].children[0].cloud_only);
        // A folder that can't be read is not an empty one, and nobody says that it holds no essay.
        assert!(tree[0].children.is_empty());
        assert_eq!(tree.iter().map(|n| n.unread).collect::<Vec<_>>(), [true, false, false, false, false, false, false, false]);
        assert_eq!(
            tree.iter().filter(|n| n.only_other_files).map(|n| n.name.as_str()).collect::<Vec<_>>(),
            ["photos 10"],
            "what Explorer hides in a folder is no file of theirs"
        );
        // Only folders were listed, each once, and never the root's trash.
        let mut listed = lister.listed.borrow().clone();
        listed.sort();
        assert_eq!(
            listed,
            [
                r"L",
                r"L\Drafts",
                r"L\broken",
                r"L\cloud",
                r"L\photos 10",
                r"L\photos 9"
            ]
            .map(PathBuf::from)
        );

        // A backup leaves out only the trash.
        let all = list_tree(&lister, Path::new("L"), true).expect("listed");
        let drafts = all.iter().find(|n| n.name == "Drafts").expect("Drafts");
        assert_eq!(names(&drafts.children), [".obsidian", "b.md"]);
        assert_eq!(names(&drafts.children[0].children), ["theirs.md"]);
        assert!(!names(&all).contains(&TRASH_DIR));
    }

    #[test]
    fn a_failing_root_is_an_error() {
        let lister = FakeLister::default();
        assert!(list_tree(&lister, Path::new("missing"), false).is_err());
    }

    #[test]
    fn cloud_attributes() {
        assert!(is_cloud_only(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS));
        assert!(is_cloud_only(FILE_ATTRIBUTE_RECALL_ON_OPEN | 0x20));
        assert!(is_cloud_only(FILE_ATTRIBUTE_OFFLINE));
        assert!(!is_cloud_only(0x20 /* ARCHIVE */));
        assert!(!is_cloud_only(
            0x80 /* NORMAL */ | 0x400 /* REPARSE_POINT: pinned placeholders stay local */
        ));
    }

    #[test]
    fn titles_become_file_names() {
        let cases = [
            ("What is virtue?", ("What is virtue", "md")),
            ("Seneca: Letters / 13", ("Seneca- Letters - 13", "md")),
            ("  spaced\t out  ", ("spaced out", "md")),
            ("\"Quoted\" <tag> *star*", ("'Quoted' tag star", "md")),
            ("ends with dots...", ("ends with dots", "md")),
            ("", ("Untitled", "md")),
            ("???", ("Untitled", "md")),
            ("CON", ("CON_", "md")),
            ("com1", ("com1_", "md")),
            ("notes.txt", ("notes", "txt")),
            ("Essay.MD", ("Essay", "MD")),
            ("v1.2 plan", ("v1.2 plan", "md")),
        ];
        for (title, (stem, ext)) in cases {
            assert_eq!(
                file_name_for_title(title),
                (stem.to_owned(), ext.to_owned()),
                "{title:?}"
            );
        }
        let long = "word ".repeat(60);
        let (stem, _) = file_name_for_title(&long);
        assert!(stem.chars().count() <= cb_types::title::MAX_STEM_CHARS);
        assert!(!stem.ends_with(' '));
    }

    #[test]
    fn names_are_validated() {
        assert_eq!(valid_name("  Notes ").expect("ok"), "Notes");
        assert_eq!(valid_name("a.b.c").expect("ok"), "a.b.c");
        for bad in [
            "",
            "  ",
            ".",
            "..",
            "a/b",
            r"a\b",
            "a:b",
            "what?",
            "a*",
            "x\u{7}",
            "dot.",
            "NUL",
            "lpt9.txt",
            "COM\u{b9}",
        ] {
            let e = valid_name(bad).expect_err(bad);
            assert_eq!(e.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
        }
        assert!(valid_name(&"x".repeat(256)).is_err());
        assert!(valid_name("CONSOLE").is_ok());
        assert!(valid_name("COM10").is_ok());
    }

    #[test]
    fn numbering_and_splitting() {
        assert_eq!(numbered("essay", Some("md"), 1), "essay.md");
        assert_eq!(numbered("essay", Some("md"), 2), "essay 2.md");
        assert_eq!(numbered("Notes", None, 3), "Notes 3");
        assert_eq!(
            split_name("a.b.md"),
            ("a.b".to_owned(), Some("md".to_owned()))
        );
        assert_eq!(split_name(".hidden"), (".hidden".to_owned(), None));
        assert_eq!(split_name("plain"), ("plain".to_owned(), None));
    }
}
