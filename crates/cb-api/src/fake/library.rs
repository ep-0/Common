//! The in-memory library: a flat map of paths (files and folders) plus documents keyed by `DocId`. Rename, move,
//! trash and Save As keep the `DocId` (§5.1 `Docs::move_path`); nothing touches the disk.
//!
//! Files given by the script get generated Markdown. A file whose name contains `1252` (for example
//! `old notes (1252).txt`) stands for a non-UTF-8 file: it opens read-only with a lossy decode.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use cb_types::{
    DocId, DocMeta, EntryId, LibraryNodeView, OpenedDoc, RecentDoc, RecoveryItem, SaveReason,
    SavedDoc, SnapshotMeta, Timestamp,
};

use super::state::{Fx, State, not_found, refused};
use super::text;
use crate::{CoreError, RecoveryRegistry};

/// The trash folder inside the library root (hidden from `library_tree`).
const TRASH: &str = ".trash";

/// Explains the read-only state of a lossy file.
const LOSSY_REASON: &str =
    "This file isn't UTF-8, so it opened read-only. Use Save As to keep a UTF-8 copy you can edit.";

pub(super) struct FileNode {
    is_dir: bool,
    text: String,
    cloud_only: bool,
    lossy: bool,
    words_hint: Option<u32>,
}

impl FileNode {
    fn dir(cloud_only: bool) -> Self {
        Self {
            is_dir: true,
            text: String::new(),
            cloud_only,
            lossy: false,
            words_hint: None,
        }
    }

    fn file(text: String) -> Self {
        Self {
            is_dir: false,
            text,
            cloud_only: false,
            lossy: false,
            words_hint: None,
        }
    }
}

pub(super) struct FakeDoc {
    path: PathBuf,
    title: String,
    /// The text as last loaded or saved (what `check_external_change` compares the file with).
    known_text: String,
    updated_at: Timestamp,
    word_count: u32,
    /// (when, open counter): the counter breaks ties between opens in the same instant.
    last_opened: Option<(Timestamp, u64)>,
    snapshots: Vec<(SnapshotMeta, String)>,
}

impl FakeDoc {
    fn meta(&self, id: DocId) -> DocMeta {
        DocMeta {
            id,
            path: self.path.clone(),
            title: self.title.clone(),
            word_count: self.word_count,
            updated_at: self.updated_at,
        }
    }
}

pub(super) struct Library {
    root: PathBuf,
    files: BTreeMap<PathBuf, FileNode>,
    docs: HashMap<DocId, FakeDoc>,
    by_path: HashMap<PathBuf, DocId>,
    opens: u64,
    next_snapshot: i64,
}

/// (doc, from, to) for every document a path operation moved: one `DocMoved` each.
pub(super) type Moves = Vec<(DocId, PathBuf, PathBuf)>;

impl Library {
    pub(super) fn new(root: PathBuf, nodes: &[LibraryNodeView]) -> Self {
        let mut lib = Self {
            root,
            files: BTreeMap::new(),
            docs: HashMap::new(),
            by_path: HashMap::new(),
            opens: 0,
            next_snapshot: 1,
        };
        for node in nodes {
            lib.add_script_node(node);
        }
        lib
    }

    fn add_script_node(&mut self, node: &LibraryNodeView) {
        if node.is_dir {
            self.files
                .insert(node.path.clone(), FileNode::dir(node.cloud_only));
            for child in &node.children {
                self.add_script_node(child);
            }
        } else {
            let stem = node
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let lossy = node.name.contains("1252");
            let mut file = FileNode::file(sample_text(&stem, lossy, node.words));
            file.cloud_only = node.cloud_only;
            file.lossy = lossy;
            file.words_hint = node.words;
            self.files.insert(node.path.clone(), file);
        }
    }

    fn trash_dir(&self) -> PathBuf {
        self.root.join(TRASH)
    }

    fn in_trash(&self, p: &Path) -> bool {
        p.starts_with(self.trash_dir())
    }

    fn is_dir(&self, p: &Path) -> bool {
        p == self.root || self.files.get(p).is_some_and(|n| n.is_dir)
    }

    /// A writable folder of the library (the root or a folder under it, outside the trash).
    fn check_dir(&self, p: &Path) -> Result<(), CoreError> {
        if self.is_dir(p) && !self.in_trash(p) {
            Ok(())
        } else {
            Err(not_found("folder"))
        }
    }

    /// True when `p` names an existing file or folder, ignoring case (NTFS: `essays` and `Essays` are one folder).
    fn taken(&self, p: &Path) -> bool {
        if self.files.contains_key(p) {
            return true;
        }
        let want = text::casefold(&p.to_string_lossy());
        self.files
            .keys()
            .any(|k| text::casefold(&k.to_string_lossy()) == want)
    }

    /// `dir\name`, or `dir\name 2.ext`, `dir\name 3.ext`, ... when taken (in any case).
    fn dedupe(&self, dir: &Path, name: &str) -> PathBuf {
        let first = dir.join(name);
        if !self.taken(&first) {
            return first;
        }
        let as_path = Path::new(name);
        let stem = as_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let ext = as_path
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let mut n = 2_u32;
        loop {
            let candidate = dir.join(format!("{stem} {n}{ext}"));
            if !self.taken(&candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    /// Gives the scripted file at `path` the document id `doc` before it is first opened (sample placements point
    /// at their documents). False when `path` is not a file or already has an id, or `doc` is already in use.
    pub(super) fn register(&mut self, path: &Path, doc: DocId) -> bool {
        let Some(node) = self.files.get(path).filter(|n| !n.is_dir) else {
            return false;
        };
        if self.by_path.contains_key(path) || self.docs.contains_key(&doc) {
            return false;
        }
        let body = node.text.clone();
        // Until the first open the tree shows the script's word count, as for any unopened file.
        let word_count = node.words_hint.unwrap_or_else(|| text::word_count(&body));
        self.by_path.insert(path.to_path_buf(), doc);
        self.docs.insert(
            doc,
            FakeDoc {
                path: path.to_path_buf(),
                title: doc_title(path, &body),
                word_count,
                known_text: body,
                updated_at: Timestamp::now(),
                last_opened: None,
                snapshots: Vec::new(),
            },
        );
        true
    }

    /// The scripted file (not a folder, outside the trash) whose name without extension is `stem`, ignoring case.
    pub(super) fn file_with_stem(&self, stem: &str) -> Option<PathBuf> {
        let want = text::casefold(stem.trim());
        self.files
            .iter()
            .filter(|(p, n)| !n.is_dir && !self.in_trash(p))
            .find(|(p, _)| {
                p.file_stem()
                    .is_some_and(|s| text::casefold(&s.to_string_lossy()) == want)
            })
            .map(|(p, _)| p.clone())
    }

    pub(super) fn tree(&self) -> Vec<LibraryNodeView> {
        let root = self.root.clone();
        self.children(&root)
    }

    fn children(&self, dir: &Path) -> Vec<LibraryNodeView> {
        let trash = self.trash_dir();
        let mut out: Vec<LibraryNodeView> = self
            .files
            .iter()
            .filter(|(p, _)| p.parent() == Some(dir) && **p != trash)
            .map(|(p, node)| LibraryNodeView {
                path: p.clone(),
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                is_dir: node.is_dir,
                words: if node.is_dir {
                    None
                } else {
                    self.by_path
                        .get(p)
                        .and_then(|d| self.docs.get(d))
                        .map(|d| d.word_count)
                        .or(node.words_hint)
                },
                cloud_only: node.cloud_only,
                children: if node.is_dir {
                    self.children(p)
                } else {
                    Vec::new()
                },
            })
            .collect();
        out.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| text::casefold(&a.name).cmp(&text::casefold(&b.name)))
        });
        out
    }

    /// The document id of the file at `path`, once it has been opened.
    pub(super) fn doc_at(&self, path: &Path) -> Option<DocId> {
        self.by_path.get(path).copied()
    }

    pub(super) fn meta(&self, doc: DocId) -> Option<DocMeta> {
        self.docs.get(&doc).map(|d| d.meta(doc))
    }

    /// Every known document with its current file text (for `search_everything`).
    pub(super) fn indexed_docs(&self) -> Vec<(DocId, DocMeta, String)> {
        self.docs
            .iter()
            .map(|(id, d)| {
                let body = self
                    .files
                    .get(&d.path)
                    .map(|n| n.text.clone())
                    .unwrap_or_default();
                (*id, d.meta(*id), body)
            })
            .collect()
    }

    /// Opens a file: assigns a `DocId` on first open, re-reads the file and records the open for Recent files.
    pub(super) fn open(
        &mut self,
        path: &Path,
        recovery: Option<RecoveryItem>,
    ) -> Result<OpenedDoc, CoreError> {
        let node = self.files.get(path).ok_or_else(|| not_found("file"))?;
        if node.is_dir {
            return Err(refused("Not opened", "That's a folder."));
        }
        let text_now = node.text.clone();
        let read_only = node.lossy.then(|| LOSSY_REASON.to_owned());
        let markdown = !path
            .extension()
            .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case("txt"));
        let id = match self.by_path.get(path) {
            Some(id) => *id,
            None => {
                let id = DocId::new();
                self.by_path.insert(path.to_path_buf(), id);
                self.docs.insert(
                    id,
                    FakeDoc {
                        path: path.to_path_buf(),
                        title: String::new(),
                        known_text: String::new(),
                        updated_at: Timestamp::now(),
                        word_count: 0,
                        last_opened: None,
                        snapshots: Vec::new(),
                    },
                );
                id
            }
        };
        self.opens += 1;
        let opens = self.opens;
        let doc = self
            .docs
            .get_mut(&id)
            .ok_or_else(|| not_found("document"))?;
        doc.title = doc_title(path, &text_now);
        doc.word_count = text::word_count(&text_now);
        doc.known_text.clone_from(&text_now);
        doc.last_opened = Some((Timestamp::now(), opens));
        Ok(OpenedDoc {
            meta: doc.meta(id),
            text: text_now,
            recovery: recovery.filter(|r| r.doc == id),
            read_only,
            markdown,
        })
    }

    /// A new Markdown file in `dir` (the root when `None`), opened.
    pub(super) fn new_doc(
        &mut self,
        dir: Option<PathBuf>,
        title: &str,
    ) -> Result<PathBuf, CoreError> {
        let dir = dir.unwrap_or_else(|| self.root.clone());
        self.check_dir(&dir)?;
        let title = if title.trim().is_empty() {
            "Untitled"
        } else {
            title.trim()
        };
        let mut stem = text::sanitize_file_name(title).unwrap_or_else(|| "Untitled".to_owned());
        // A title is free text; one that is a Windows device name ("Con") gets a file name Windows accepts.
        if is_device_name(&stem) {
            stem.push('_');
        }
        let path = self.dedupe(&dir, &format!("{stem}.md"));
        self.files
            .insert(path.clone(), FileNode::file(format!("# {title}\n\n")));
        Ok(path)
    }

    pub(super) fn create_folder(
        &mut self,
        parent: &Path,
        name: &str,
    ) -> Result<PathBuf, CoreError> {
        self.check_dir(parent)?;
        let name = text::sanitize_file_name(name)
            .ok_or_else(|| refused("Not created", "A folder needs a name."))?;
        check_reserved(&name, "Not created")?;
        let path = self.dedupe(parent, &name);
        self.files.insert(path.clone(), FileNode::dir(false));
        Ok(path)
    }

    /// Moves a file or folder (with everything under it) and every document inside.
    fn move_node(&mut self, from: &Path, to: &Path) -> Moves {
        let keys: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|k| k.starts_with(from))
            .cloned()
            .collect();
        let mut moves = Vec::new();
        for old in keys {
            let new = match old.strip_prefix(from) {
                Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
                _ => to.to_path_buf(),
            };
            if let Some(node) = self.files.remove(&old) {
                self.files.insert(new.clone(), node);
            }
            if let Some(id) = self.by_path.remove(&old) {
                if let Some(doc) = self.docs.get_mut(&id) {
                    doc.path.clone_from(&new);
                }
                self.by_path.insert(new.clone(), id);
                moves.push((id, old, new));
            }
        }
        moves
    }

    fn check_movable(&self, p: &Path) -> Result<(), CoreError> {
        if p == self.root || *p == self.trash_dir() || !self.files.contains_key(p) {
            return Err(not_found("file or folder"));
        }
        Ok(())
    }

    pub(super) fn rename(
        &mut self,
        from: &Path,
        to_name: &str,
    ) -> Result<(PathBuf, Moves), CoreError> {
        self.check_movable(from)?;
        let mut name = text::sanitize_file_name(to_name)
            .ok_or_else(|| refused("Not renamed", "A name can't be empty."))?;
        let is_dir = self.is_dir(from);
        if !is_dir
            && Path::new(&name).extension().is_none()
            && let Some(ext) = from.extension()
        {
            name = format!("{name}.{}", ext.to_string_lossy());
        }
        check_reserved(&name, "Not renamed")?;
        let parent = from
            .parent()
            .map_or_else(|| self.root.clone(), Path::to_path_buf);
        let wanted = parent.join(&name);
        if wanted == from {
            return Ok((from.to_path_buf(), Vec::new()));
        }
        // A rename that only changes case keeps the name (it is not a clash with itself).
        let same_but_case =
            text::casefold(&wanted.to_string_lossy()) == text::casefold(&from.to_string_lossy());
        let to = if same_but_case {
            wanted
        } else {
            self.dedupe(&parent, &name)
        };
        let moves = self.move_node(from, &to);
        Ok((to, moves))
    }

    pub(super) fn move_to(
        &mut self,
        from: &Path,
        to_dir: &Path,
    ) -> Result<(PathBuf, Moves), CoreError> {
        self.check_movable(from)?;
        self.check_dir(to_dir)?;
        if to_dir.starts_with(from) {
            return Err(refused("Not moved", "A folder can't move into itself."));
        }
        if from.parent() == Some(to_dir) {
            return Ok((from.to_path_buf(), Vec::new()));
        }
        let name = from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let to = self.dedupe(to_dir, &name);
        let moves = self.move_node(from, &to);
        Ok((to, moves))
    }

    pub(super) fn trash(&mut self, path: &Path) -> Result<(PathBuf, Moves), CoreError> {
        self.check_movable(path)?;
        if self.in_trash(path) {
            return Err(refused("Not moved", "That is already in the trash."));
        }
        let trash = self.trash_dir();
        self.files
            .entry(trash.clone())
            .or_insert_with(|| FileNode::dir(false));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let to = self.dedupe(&trash, &name);
        let moves = self.move_node(path, &to);
        Ok((to, moves))
    }

    /// Most recently opened first; `limit` 0 = all.
    pub(super) fn recent(&self, limit: u32) -> Vec<RecentDoc> {
        let mut docs: Vec<(&DocId, &FakeDoc)> = self
            .docs
            .iter()
            .filter(|(_, d)| d.last_opened.is_some())
            .collect();
        docs.sort_by_key(|(_, d)| std::cmp::Reverse(d.last_opened));
        let limit = if limit == 0 {
            usize::MAX
        } else {
            usize::try_from(limit).unwrap_or(usize::MAX)
        };
        docs.into_iter()
            .take(limit)
            .filter_map(|(id, d)| {
                let (at, _) = d.last_opened?;
                Some(RecentDoc {
                    meta: d.meta(*id),
                    last_opened_at: at,
                    exists: self.files.get(&d.path).is_some_and(|n| !n.is_dir),
                })
            })
            .collect()
    }

    pub(super) fn forget_recent(&mut self, doc: DocId) -> Result<(), CoreError> {
        self.docs
            .get_mut(&doc)
            .ok_or_else(|| not_found("document"))?
            .last_opened = None;
        Ok(())
    }

    fn doc_mut(&mut self, doc: DocId) -> Result<&mut FakeDoc, CoreError> {
        self.docs.get_mut(&doc).ok_or_else(|| not_found("document"))
    }

    /// Writes the document's file. An explicit save takes a snapshot when the text changed since the last one.
    pub(super) fn save(
        &mut self,
        doc: DocId,
        body: String,
        reason: SaveReason,
    ) -> Result<SavedDoc, CoreError> {
        let path = self.doc_mut(doc)?.path.clone();
        match self.files.get(&path) {
            Some(node) if node.is_dir => {
                return Err(refused("Not saved", "That path is now a folder."));
            }
            Some(node) if node.lossy => {
                return Err(refused("Not saved", LOSSY_REASON));
            }
            _ => {}
        }
        self.files
            .insert(path.clone(), FileNode::file(body.clone()));
        let snapshot_id = self.next_snapshot;
        let d = self.doc_mut(doc)?;
        d.title = doc_title(&path, &body);
        d.word_count = text::word_count(&body);
        d.updated_at = Timestamp::now();
        let changed = d.snapshots.last().is_none_or(|(_, t)| *t != body);
        let snapshot = reason == SaveReason::Explicit && changed;
        if snapshot {
            d.snapshots.push((
                SnapshotMeta {
                    id: snapshot_id,
                    created_at: d.updated_at,
                    reason: "save".to_owned(),
                    words: d.word_count,
                },
                body.clone(),
            ));
        }
        d.known_text = body;
        let meta = d.meta(doc);
        if snapshot {
            self.next_snapshot += 1;
        }
        Ok(SavedDoc { meta, snapshot })
    }

    /// Writes `body` to `dest` and moves the `DocId` there; the old file keeps its content and loses its id.
    pub(super) fn save_as(
        &mut self,
        doc: DocId,
        body: String,
        dest: &Path,
    ) -> Result<(SavedDoc, PathBuf), CoreError> {
        let mut dest = dest.to_path_buf();
        if dest.extension().is_none() {
            dest.set_extension("md");
        }
        self.check_writable(&dest)?;
        let old = self.doc_mut(doc)?.path.clone();
        // Two DocIds must never share a file (later renames would move only one of them).
        let want = text::casefold(&dest.to_string_lossy());
        if self
            .by_path
            .iter()
            .any(|(p, d)| *d != doc && text::casefold(&p.to_string_lossy()) == want)
        {
            return Err(refused(
                "Not saved",
                "Another document already uses that file. Choose another name.",
            ));
        }
        self.files
            .insert(dest.clone(), FileNode::file(body.clone()));
        if self.by_path.get(&old) == Some(&doc) {
            self.by_path.remove(&old);
        }
        self.by_path.insert(dest.clone(), doc);
        let d = self.doc_mut(doc)?;
        d.path.clone_from(&dest);
        d.title = doc_title(&dest, &body);
        d.word_count = text::word_count(&body);
        d.updated_at = Timestamp::now();
        d.known_text = body;
        let meta = d.meta(doc);
        Ok((
            SavedDoc {
                meta,
                snapshot: false,
            },
            old,
        ))
    }

    /// A file may be written to `p` when it is not a folder and, inside the library, its folder exists.
    fn check_writable(&self, p: &Path) -> Result<(), CoreError> {
        if self.is_dir(p) {
            return Err(refused("Not saved", "That path is a folder."));
        }
        if p.starts_with(&self.root) {
            let parent = p.parent().unwrap_or(&self.root);
            self.check_dir(parent)?;
        }
        Ok(())
    }

    /// Export and print output (any folder; inside the library it appears in the tree).
    pub(super) fn write_file(&mut self, p: &Path, body: String) -> Result<(), CoreError> {
        self.check_writable(p)?;
        self.files.insert(p.to_path_buf(), FileNode::file(body));
        Ok(())
    }

    pub(super) fn external_change(&self, doc: DocId) -> Result<Option<String>, CoreError> {
        let d = self.docs.get(&doc).ok_or_else(|| not_found("document"))?;
        Ok(self
            .files
            .get(&d.path)
            .filter(|n| !n.is_dir && n.text != d.known_text)
            .map(|n| n.text.clone()))
    }

    pub(super) fn snapshot(
        &mut self,
        doc: DocId,
        body: String,
        reason: &str,
    ) -> Result<SnapshotMeta, CoreError> {
        let id = self.next_snapshot;
        let d = self.doc_mut(doc)?;
        let meta = SnapshotMeta {
            id,
            created_at: Timestamp::now(),
            reason: reason.to_owned(),
            words: text::word_count(&body),
        };
        d.snapshots.push((meta.clone(), body));
        self.next_snapshot += 1;
        Ok(meta)
    }

    /// Newest first.
    pub(super) fn snapshots(&self, doc: DocId) -> Result<Vec<SnapshotMeta>, CoreError> {
        let d = self.docs.get(&doc).ok_or_else(|| not_found("document"))?;
        Ok(d.snapshots.iter().rev().map(|(m, _)| m.clone()).collect())
    }

    pub(super) fn snapshot_text(&self, doc: DocId, id: i64) -> Result<String, CoreError> {
        let d = self.docs.get(&doc).ok_or_else(|| not_found("document"))?;
        d.snapshots
            .iter()
            .find(|(m, _)| m.id == id)
            .map(|(_, t)| t.clone())
            .ok_or_else(|| not_found("snapshot"))
    }
}

impl State {
    /// Binds every document a scripted placement names to the scripted file with that title (the placement's
    /// DocId becomes the file's, so opening it, `Used in` links and `record_insertion` line up), and gives each such
    /// document its folio holding the entries placed there, oldest first. A placement whose title matches no file
    /// keeps its DocId (a document outside the library) and gets no folio.
    pub(super) fn link_placed_docs(&mut self) {
        /// (creation order, entry) of an entry placed in a document.
        type Member = (u64, EntryId);
        let mut placed: Vec<(DocId, String, Vec<Member>)> = Vec::new();
        for e in self.entries.values().filter(|e| !e.trashed) {
            let member = (e.seq, e.detail.summary.id);
            for p in &e.detail.placements {
                match placed.iter_mut().find(|(d, _, _)| *d == p.doc) {
                    Some((_, _, members)) => members.push(member),
                    None => placed.push((p.doc, p.doc_title.clone(), vec![member])),
                }
            }
        }
        placed.sort_by(|a, b| a.1.cmp(&b.1));
        for (doc, title, mut members) in placed {
            let Some(path) = self.library.file_with_stem(&title) else {
                continue;
            };
            if !self.library.register(&path, doc) {
                continue;
            }
            members.sort_unstable();
            members.dedup();
            let folio = self.folio_for_doc(doc, &title);
            if let Some(c) = self.collections.iter_mut().find(|c| c.id == folio) {
                c.members.extend(members.into_iter().map(|(_, id)| id));
            }
        }
    }

    /// Opens a file with its recovery journal (when one exists for its document).
    pub(super) fn open_doc(&mut self, path: &Path) -> Result<OpenedDoc, CoreError> {
        let recovery = self
            .library
            .doc_at(path)
            .and_then(|doc| self.recovery.item(doc));
        self.library.open(path, recovery)
    }

    /// One `DocMoved` per moved document; recovery slots and journals follow.
    pub(super) fn apply_moves(&mut self, moves: Moves, trashed: bool, fx: &mut Fx) {
        for (doc, from, to) in moves {
            self.recovery.moved(doc, to.clone());
            fx.emit(cb_types::CoreEvent::DocMoved {
                doc,
                from,
                to,
                trashed,
            });
        }
    }
}

/// Refuses a file or folder name the library or Windows reserves: the trash folder's name (in any case) and the
/// device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9, with or without an extension).
fn check_reserved(name: &str, title: &str) -> Result<(), CoreError> {
    if text::casefold(name) == TRASH {
        return Err(refused(
            title,
            "That name is reserved for the library's trash.",
        ));
    }
    if is_device_name(name) {
        return Err(refused(
            title,
            format!("Windows reserves the name \"{name}\"."),
        ));
    }
    Ok(())
}

/// A Windows device name, alone or with an extension ("nul", "COM1.txt").
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|n| n.len() == 1 && n.chars().all(|c| matches!(c, '1'..='9')))
}

/// The first `# heading`, else the file stem.
fn doc_title(path: &Path, body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find_map(|l| {
            l.strip_prefix("# ")
                .map(str::trim)
                .filter(|t| !t.is_empty())
        })
        .map(str::to_owned)
        .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "Untitled".to_owned())
}

/// Generated content for a scripted file (about `words` long when given).
fn sample_text(stem: &str, lossy: bool, words: Option<u32>) -> String {
    const PARAGRAPHS: [&str; 4] = [
        "A first paragraph sets out the question, and a second one complicates it.",
        "Notes from the margin of the book come back here, quoted and cited, until the argument can stand on its own.",
        "Some of this is borrowed and some of it is mine; the citations keep the difference visible.",
        "The draft ends where the thinking does, for now.",
    ];
    if lossy {
        return format!(
            "{stem}\n\nNotes from the caf\u{FFFD} \u{FFFD} r\u{FFFD}sum\u{FFFD} of the first draft.\n"
        );
    }
    let target = words.map_or(60, |w| w.min(2_000));
    let mut body = format!("# {stem}\n\n");
    let mut i = 0;
    while text::word_count(&body) < target {
        body.push_str(PARAGRAPHS[i % PARAGRAPHS.len()]);
        body.push_str("\n\n");
        i += 1;
    }
    body
}
