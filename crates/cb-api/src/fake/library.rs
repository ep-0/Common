//! The in-memory library: a flat map of paths (files and folders) plus documents keyed by `DocId`. Rename, move,
//! trash and Save As keep the `DocId` (§5.1 `Docs::move_path`); nothing touches the disk.
//!
//! Files given by the script get generated Markdown. A file whose name contains `1252` (for example
//! `old notes (1252).txt`) stands for a non-UTF-8 file: it opens read-only with a lossy decode.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use cb_types::title::{UNTITLED, file_stem_for, is_untitled, title_for_file};
use cb_types::{
    Beside, BesideId, Cutting, CuttingId, DocId, DocMeta, EntryId, FileText, FolderContents, LibraryNodeView, OpenedDoc, RecentDoc,
    RecoveryItem, SaveReason, SavedDoc, SessionState, ShelfEssay, SnapshotMeta, TabState, Timestamp, folder_name, kept,
    natural_cmp,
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
    /// The text as last loaded or saved: a file with another one was changed by another program.
    known_text: String,
    /// What cb-core calls `Known`: the text the essay was opened with until something else is written, what another
    /// program wrote once it was kept, and whether anything was written since it was opened.
    opened: Option<String>,
    asked: Option<String>,
    written: bool,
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
    /// Where each file or folder in the trash was, its title, and when it went there.
    pub(super) origins: HashMap<PathBuf, (PathBuf, String, Timestamp)>,
    /// The essays made by `save_new_doc`, by the caller's id.
    drafts: HashMap<DocId, DocId>,
    /// The folders that essays without a file are to be made in, by the caller's id.
    places: HashMap<DocId, PathBuf>,
    /// The title the app gave a document; an empty one when a person named it.
    own_titles: HashMap<DocId, String>,
    /// What was put aside with the essays, and whether it was deleted again.
    cuttings: Vec<(Cutting, bool)>,
    /// The same for remarks, objections and steps.
    beside: Vec<(Beside, bool)>,
    /// The line left with an essay for next time.
    stopped: HashMap<DocId, String>,
}

/// (doc, from, to, title) for every document a path operation moved: one `DocMoved` each.
pub(super) type Moves = Vec<(DocId, PathBuf, PathBuf, String)>;

impl Library {
    pub(super) fn new(root: PathBuf, nodes: &[LibraryNodeView]) -> Self {
        let mut lib = Self {
            root,
            files: BTreeMap::new(),
            docs: HashMap::new(),
            by_path: HashMap::new(),
            opens: 0,
            next_snapshot: 1,
            origins: HashMap::new(),
            drafts: HashMap::new(),
            places: HashMap::new(),
            own_titles: HashMap::new(),
            cuttings: Vec::new(),
            beside: Vec::new(),
            stopped: HashMap::new(),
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

    pub(super) fn in_trash(&self, p: &Path) -> bool {
        p.starts_with(self.trash_dir())
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    /// Everything below `dir`, and whether it is a folder.
    pub(super) fn below(&self, dir: &Path) -> impl Iterator<Item = (&Path, bool)> {
        self.files.iter().filter(move |(p, _)| p.starts_with(dir) && *p != dir).map(|(p, n)| (p.as_path(), n.is_dir))
    }

    /// A file that was in the library without being known is an essay from now on, last changed `at`.
    pub(super) fn found(&mut self, path: &Path, doc: DocId, at: Timestamp) -> bool {
        if !self.register(path, doc) {
            return false;
        }
        if let Some(d) = self.docs.get_mut(&doc) {
            (d.updated_at, d.last_opened) = (at, Some((at, 0)));
            if is_untitled(&d.title) {
                self.own_titles.insert(doc, String::new());
            }
        }
        true
    }

    /// The essays in `files`, each with the place of its folder, and the others that were opened.
    pub(super) fn on_shelf(&self, files: &[(PathBuf, Option<u32>)]) -> Vec<ShelfEssay> {
        let there = files.iter().filter_map(|(path, folder)| {
            let id = self.doc_at(path)?;
            let title = self.docs.get(&id)?.title.clone();
            Some(ShelfEssay { id, title, path: path.clone(), folder: *folder, exists: true })
        });
        let others = self.docs.iter().filter(|(_, d)| {
            d.last_opened.is_some() && !self.in_trash(&d.path) && !files.iter().any(|(path, _)| *path == d.path)
        });
        there
            .chain(others.map(|(id, d)| ShelfEssay {
                id: *id,
                title: d.title.clone(),
                path: d.path.clone(),
                folder: None,
                exists: self.files.contains_key(&d.path),
            }))
            .collect()
    }

    /// The essay of this draft is to be made in `dir`.
    pub(super) fn draft_in(&mut self, draft: DocId, dir: PathBuf) {
        self.places.insert(draft, dir);
    }

    pub(super) fn is_dir(&self, p: &Path) -> bool {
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
                title: title_at(path, ""),
                word_count,
                known_text: body,
                opened: None,
                asked: None,
                written: false,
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

    pub(super) fn children(&self, dir: &Path) -> Vec<LibraryNodeView> {
        let trash = self.trash_dir();
        let mut out: Vec<LibraryNodeView> = self
            .files
            .iter()
            .filter(|(p, node)| {
                // Folders with a dot belong to other programs.
                let dotted = node.is_dir && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
                p.parent() == Some(dir) && **p != trash && !dotted
            })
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
                .then_with(|| natural_cmp(&a.name, &b.name))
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

    /// An editor takes the text of this essay now.
    pub(super) fn start_editing(&mut self, doc: DocId) {
        let Some(d) = self.docs.get_mut(&doc) else { return };
        if let Some(node) = self.files.get(&d.path) {
            d.known_text.clone_from(&node.text);
            d.opened = Some(node.text.clone());
        }
        (d.asked, d.written) = (None, false);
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
                        known_text: text_now.clone(),
                        opened: Some(text_now.clone()),
                        asked: None,
                        written: false,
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
        doc.title = title_at(path, &doc.title);
        doc.word_count = text::word_count(&text_now);
        doc.last_opened = Some((Timestamp::now(), opens));
        Ok(OpenedDoc {
            meta: doc.meta(id),
            recovery: recovery
                .filter(|r| r.doc == id && r.journal_text != text_now && !r.journal_text.trim().is_empty()),
            text: text_now,
            read_only,
            markdown,
            sheet: false,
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
        let path = self.dedupe(&dir, &format!("{}.md", file_stem_for(title)));
        self.files
            .insert(path.clone(), FileNode::file(String::new()));
        // The title as it was typed is the document's from the start.
        let doc = DocId::new();
        if self.register(&path, doc) {
            self.doc_mut(doc)?.title = title_at(&path, title);
        }
        Ok(path)
    }

    pub(super) fn create_folder(
        &mut self,
        parent: &Path,
        name: &str,
    ) -> Result<PathBuf, CoreError> {
        let name = good_name(name)?;
        self.check_dir(parent)?;
        let path = parent.join(&name);
        if self.taken(&path) {
            return Err(self.name_taken(&name, parent));
        }
        self.files.insert(path.clone(), FileNode::dir(false));
        Ok(path)
    }

    /// The folder at the top level called `name`, made if there is none.
    pub(super) fn folder_called(&mut self, name: &str) -> Result<PathBuf, CoreError> {
        let path = self.root.join(name);
        if self.files.get(&path).is_some_and(|n| n.is_dir) {
            return Ok(path);
        }
        let root = self.root.clone();
        self.create_folder(&root, name)
    }

    /// The folder a document is in.
    pub(super) fn folder_of(&self, doc: DocId) -> Option<PathBuf> {
        self.docs.get(&doc)?.path.parent().map(Path::to_path_buf)
    }

    /// `dir` has a folder called `name` already.
    fn name_taken(&self, name: &str, dir: &Path) -> CoreError {
        let place = (dir != self.root).then(|| dir.file_name().map(|n| n.to_string_lossy().into_owned())).flatten();
        CoreError::name_taken(name, place.as_deref())
    }

    /// Moves a file or folder (with everything under it) and every document inside. `named` is what the person just
    /// called the document.
    fn move_node(&mut self, from: &Path, to: &Path, named: Option<&str>) -> Moves {
        let keys: Vec<PathBuf> = self
            .files
            .keys()
            .filter(|k| k.starts_with(from))
            .cloned()
            .collect();
        let after = |path: &Path| match path.strip_prefix(from) {
            Ok(rest) if !rest.as_os_str().is_empty() => to.join(rest),
            _ => to.to_path_buf(),
        };
        // The essays begun in a folder, and what was deleted from it, belong where it is now.
        for dir in self.places.values_mut().filter(|dir| dir.starts_with(from)) {
            *dir = after(dir);
        }
        for (was, _, _) in self.origins.values_mut().filter(|o| o.0.starts_with(from) && o.0 != from) {
            *was = after(was);
        }
        let mut moves = Vec::new();
        for old in keys {
            let new = after(&old);
            if let Some(node) = self.files.remove(&old) {
                self.files.insert(new.clone(), node);
            }
            if let Some(id) = self.by_path.remove(&old) {
                let mut title = String::new();
                if let Some(doc) = self.docs.get_mut(&id) {
                    doc.path.clone_from(&new);
                    doc.title = title_at(&new, named.unwrap_or(&doc.title));
                    title.clone_from(&doc.title);
                }
                self.by_path.insert(new.clone(), id);
                moves.push((id, old, new, title));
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
        if to_name.trim().is_empty() {
            return Err(refused("Not renamed", "A name can't be empty."));
        }
        let named = (!self.is_dir(from)).then_some(to_name.trim());
        let name = match named {
            Some(title) => {
                let ext = from.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                format!("{}{ext}", file_stem_for(title.strip_suffix(&ext).unwrap_or(title)))
            }
            None => good_name(to_name)?,
        };
        let parent = from
            .parent()
            .map_or_else(|| self.root.clone(), Path::to_path_buf);
        let wanted = parent.join(&name);
        if wanted == from {
            return Ok((wanted, self.move_node(from, from, named)));
        }
        // A rename that only changes case keeps the name (it is not a clash with itself).
        let same_but_case =
            text::casefold(&wanted.to_string_lossy()) == text::casefold(&from.to_string_lossy());
        let to = if same_but_case {
            wanted
        } else if named.is_none() && self.taken(&wanted) {
            return Err(self.name_taken(&name, &parent));
        } else {
            self.dedupe(&parent, &name)
        };
        let moves = self.move_node(from, &to, named);
        Ok((to, moves))
    }

    pub(super) fn move_to(
        &mut self,
        from: &Path,
        to_dir: &Path,
    ) -> Result<(PathBuf, Moves), CoreError> {
        self.check_movable(from)?;
        self.check_dir(to_dir)?;
        if self.in_trash(from) {
            return self.put_back(from, Some(to_dir));
        }
        if to_dir.starts_with(from) {
            return Err(refused("Not moved", "A folder can't go into itself."));
        }
        if from.parent() == Some(to_dir) {
            return Ok((from.to_path_buf(), Vec::new()));
        }
        let mut name = from
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.is_dir(from) && self.taken(&to_dir.join(&name)) {
            return Err(self.name_taken(&name, to_dir));
        }
        if let Some(title) = self.doc_at(from).and_then(|d| self.docs.get(&d)).map(|d| &d.title) {
            // The number it got where its name was taken goes where that is free.
            let ext = from.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            name = format!("{}{ext}", file_stem_for(title));
        }
        let to = self.dedupe(to_dir, &name);
        let moves = self.move_node(from, &to, None);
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
        let title = self.by_path.get(path).and_then(|d| self.docs.get(d)).map(|d| d.title.clone());
        let title = title.unwrap_or_else(|| if self.is_dir(path) { name.clone() } else { title_at(path, "") });
        self.origins.insert(to.clone(), (path.to_path_buf(), title, Timestamp::now()));
        let moves = self.move_node(path, &to, None);
        Ok((to, moves))
    }

    /// What is directly in the trash: path, title, what it holds if it is a folder, and when it went there.
    pub(super) fn trashed(&self) -> Vec<(PathBuf, String, Option<FolderContents>, Option<Timestamp>)> {
        let trash = self.trash_dir();
        let inside = self.files.iter().filter(|(p, _)| p.parent() == Some(trash.as_path()));
        inside
            .map(|(p, node)| {
                let origin = self.origins.get(p);
                let title = origin.map_or_else(|| title_at(p, ""), |o| o.1.clone());
                let holds = node.is_dir.then(|| self.contents(p).ok()).flatten();
                (p.clone(), title, holds, origin.map(|o| o.2))
            })
            .collect()
    }

    /// Back to where it was, or into `to_dir`, beside anything that is there now.
    pub(super) fn put_back(&mut self, from: &Path, to_dir: Option<&Path>) -> Result<(PathBuf, Moves), CoreError> {
        if !self.in_trash(from) || !self.files.contains_key(from) {
            return Err(not_found("essay"));
        }
        let (was, title) = match self.origins.remove(from) {
            Some((was, title, _)) => (was, Some(title)),
            None => (from.to_path_buf(), None),
        };
        let dir = to_dir.or(was.parent()).filter(|d| self.check_dir(d).is_ok()).map_or_else(|| self.root.clone(), Path::to_path_buf);
        let name = was.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = self.dedupe(&dir, &name);
        // The title of a folder is not that of the essays in it.
        let title = title.filter(|_| !self.is_dir(from));
        let moves = self.move_node(from, &to, title.as_deref());
        Ok((to, moves))
    }

    /// Deletes one thing directly in the trash for good, with the documents in it.
    pub(super) fn delete_for_good(&mut self, p: &Path) -> bool {
        if p.parent() != Some(self.trash_dir().as_path()) || !self.files.contains_key(p) {
            return false;
        }
        self.files.retain(|k, _| !k.starts_with(p));
        self.by_path.retain(|k, _| !k.starts_with(p));
        self.docs.retain(|_, d| !d.path.starts_with(p));
        self.origins.remove(p);
        true
    }

    /// Most recently opened first; `limit` 0 = all.
    pub(super) fn recent(&self, limit: u32) -> Vec<RecentDoc> {
        let mut docs: Vec<(&DocId, &FakeDoc)> = self
            .docs
            .iter()
            .filter(|(_, d)| d.last_opened.is_some() && !self.in_trash(&d.path))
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

    /// Keeps a version, unless the last one has this text or there is nothing in it.
    pub(super) fn keep(&mut self, doc: DocId, body: &str, reason: &str) -> Result<bool, CoreError> {
        let last = self.doc_mut(doc)?.snapshots.last_mut();
        if let Some((meta, text)) = last
            && text == body
        {
            if kept::is_automatic(&meta.reason) && !kept::is_automatic(reason) {
                reason.clone_into(&mut meta.reason);
            }
            return Ok(false);
        }
        if body.trim().is_empty() {
            return Ok(false);
        }
        self.snapshot(doc, body.to_owned(), reason).map(|_| true)
    }

    /// What cb-core does before it writes an essay: another program's text stays, and is an error.
    fn before_writing(&mut self, doc: DocId, body: &str, reason: SaveReason) -> Result<(), CoreError> {
        let d = self.doc_mut(doc)?;
        let (path, known) = (d.path.clone(), d.known_text.clone());
        let Some(theirs) = self.files.get(&path).map(|n| n.text.clone()).filter(|t| t != body) else { return Ok(()) };
        let d = self.doc_mut(doc)?;
        let first = d.opened.take();
        let asked = d.asked.as_ref() == Some(&theirs);
        if theirs != known && reason != SaveReason::KeepMine {
            if !asked {
                if let Some(first) = first {
                    self.keep(doc, &first, kept::OPENED)?;
                }
                self.keep(doc, &theirs, kept::ELSEWHERE)?;
                self.keep(doc, body, kept::OURS)?;
                self.doc_mut(doc)?.asked = Some(theirs);
            }
            return Err(CoreError::changed_elsewhere());
        }
        match reason {
            SaveReason::KeepMine if !asked => {
                self.keep(doc, &theirs, kept::ELSEWHERE)?;
            }
            SaveReason::Restored => {
                self.keep(doc, &theirs, kept::BEFORE_RESTORE)?;
            }
            _ => {
                if let Some(first) = first {
                    self.keep(doc, &first, kept::OPENED)?;
                }
            }
        }
        self.doc_mut(doc)?.written = true;
        Ok(())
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
        self.before_writing(doc, &body, reason)?;
        self.files
            .insert(path.clone(), FileNode::file(body.clone()));
        let d = self.doc_mut(doc)?;
        d.title = title_at(&path, &d.title);
        d.word_count = text::word_count(&body);
        d.updated_at = Timestamp::now();
        d.known_text.clone_from(&body);
        d.asked = None;
        let meta = d.meta(doc);
        let snapshot = reason == SaveReason::Explicit && self.keep(doc, &body, kept::SAVED)?;
        Ok(SavedDoc { meta, snapshot })
    }

    /// The document `save_new` made for `draft`, or `draft` itself when that is one.
    pub(super) fn known(&self, draft: DocId) -> Option<DocId> {
        self.drafts.get(&draft).copied().or_else(|| self.docs.contains_key(&draft).then_some(draft))
    }

    pub(super) fn path_of(&self, doc: DocId) -> Result<PathBuf, CoreError> {
        self.docs.get(&doc).map(|d| d.path.clone()).ok_or_else(|| not_found("document"))
    }

    /// Writes to the file made for `draft`, which is made now if there is none.
    pub(super) fn save_new(&mut self, draft: DocId, body: String, reason: SaveReason) -> Result<SavedDoc, CoreError> {
        let doc = match self.drafts.get(&draft) {
            Some(doc) => *doc,
            None => {
                let dir = self.places.remove(&draft).filter(|dir| self.check_dir(dir).is_ok());
                let path = self.new_doc(dir, UNTITLED)?;
                let meta = self.open(&path, None)?.meta;
                self.drafts.insert(draft, meta.id);
                self.own_titles.insert(meta.id, meta.title);
                meta.id
            }
        };
        self.save(doc, body, reason)
    }

    fn is_unnamed(&self, doc: DocId) -> bool {
        self.docs.get(&doc).is_some_and(|d| {
            d.path.starts_with(&self.root)
                && !self.in_trash(&d.path)
                && self.own_titles.get(&doc).map_or_else(|| is_untitled(&d.title), |own| *own == d.title)
        })
    }

    /// The document has the name the app gave it.
    pub(super) fn named_by_the_app(&mut self, doc: DocId) {
        if let Some(d) = self.docs.get(&doc) {
            self.own_titles.insert(doc, d.title.clone());
        }
    }

    /// The title of an essay that isn't in the trash.
    pub(super) fn title_of_kept(&self, doc: DocId) -> Option<String> {
        let d = self.docs.get(&doc)?;
        (self.files.contains_key(&d.path) && !self.in_trash(&d.path)).then(|| d.title.clone())
    }

    /// The text in a file, if there is one.
    pub(super) fn text_at(&self, path: &Path) -> Option<String> {
        self.files.get(path).filter(|n| !n.is_dir).map(|n| n.text.clone())
    }

    /// The document at `path` has the name a person gave it.
    pub(super) fn named_by_a_person(&mut self, path: &Path) {
        if let Some(doc) = self.by_path.get(path) {
            self.own_titles.insert(*doc, String::new());
        }
    }

    /// Names the document after its first line, unless a person named it.
    pub(super) fn name_after_text(&mut self, doc: DocId, title: &str) -> Result<Moves, CoreError> {
        let d = self.docs.get(&doc).ok_or_else(|| not_found("document"))?;
        let path = d.path.clone();
        if self.files.get(&path).is_some_and(|n| n.text != d.known_text) {
            return Ok(Moves::new());
        }
        if title.trim().is_empty() || d.title == title.trim() || !self.is_unnamed(doc) {
            return Ok(Moves::new());
        }
        let (_, moves) = self.rename(&path, title)?;
        let title = self.doc_mut(doc)?.title.clone();
        self.own_titles.insert(doc, title);
        Ok(moves)
    }

    /// Writes what is unsaved, names the document, and puts one without a word and without a name in the trash, unless
    /// notes were `gathered` for it. The moves this made, and whether it went to the trash.
    pub(super) fn close(
        &mut self,
        doc: DocId,
        unsaved: Option<String>,
        title: Option<&str>,
        gathered: bool,
        begun: Option<&str>,
    ) -> Result<(Moves, Moves), CoreError> {
        let doc = match (self.known(doc), unsaved) {
            (Some(doc), Some(text)) => self.save(doc, text, SaveReason::BeforeClose)?.meta.id,
            (Some(doc), None) => doc,
            (None, Some(text)) if !text.trim().is_empty() => self.save_new(doc, text, SaveReason::BeforeClose)?.meta.id,
            (None, _) => return Ok((Moves::new(), Moves::new())),
        };
        let named = title.map_or_else(|| Ok(Moves::new()), |t| self.name_after_text(doc, t))?;
        let d = self.doc_mut(doc)?;
        if std::mem::take(&mut d.written) {
            let last = d.known_text.clone();
            self.keep(doc, &last, kept::CLOSED)?;
        }
        let d = self.docs.get(&doc).ok_or_else(|| not_found("document"))?;
        let blank = |text: &str| text.trim().is_empty() || Some(text.trim()) == begun.map(str::trim);
        let blank = self.files.get(&d.path).is_some_and(|n| !n.is_dir && !n.lossy && blank(&n.text))
            && d.snapshots.iter().all(|(s, text)| s.words == 0 || blank(text))
            && self.cuttings(doc).is_empty()
            && self.beside(doc).is_empty()
            && self.where_stopped(doc).is_none();
        let path = d.path.clone();
        let trashed = if blank && !gathered && self.is_unnamed(doc) { self.trash(&path)?.1 } else { Moves::new() };
        Ok((named, trashed))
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
        d.title = title_at(&dest, &d.title);
        d.word_count = text::word_count(&body);
        d.updated_at = Timestamp::now();
        d.known_text = body;
        d.asked = None;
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

    pub(super) fn text_in_file(&self, doc: DocId) -> Result<FileText, CoreError> {
        let d = self.docs.get(&doc).ok_or_else(|| not_found("document"))?;
        let node = self.files.get(&d.path).filter(|n| !n.is_dir).ok_or_else(|| not_found("file"))?;
        Ok(FileText {
            text: node.text.clone(),
            read_only: node.lossy.then(|| LOSSY_REASON.to_owned()),
            changed: node.text != d.known_text,
        })
    }

    pub(super) fn took_text(&mut self, doc: DocId, body: String, before: &str) -> Result<(), CoreError> {
        let asked = self.doc_mut(doc)?.asked.take();
        self.keep(doc, before, if asked.is_some() { kept::OURS } else { kept::WRITING })?;
        let d = self.doc_mut(doc)?;
        d.opened = (asked.as_ref() != Some(&body)).then(|| body.clone());
        d.known_text = body;
        Ok(())
    }

    /// Whether it is asked which of two texts to keep.
    pub(super) fn is_asked(&self, doc: DocId) -> bool {
        self.docs.get(&doc).is_some_and(|d| d.asked.is_some())
    }

    pub(super) fn put_aside(&mut self, doc: DocId, text: String) -> Result<Cutting, CoreError> {
        self.doc_mut(doc)?;
        let cutting = Cutting { id: CuttingId::new(), doc, text, created_at: Timestamp::now() };
        self.cuttings.push((cutting.clone(), false));
        Ok(cutting)
    }

    pub(super) fn cuttings(&self, doc: DocId) -> Vec<Cutting> {
        let there = self.cuttings.iter().rev().filter(|(c, deleted)| c.doc == doc && !deleted);
        there.map(|(c, _)| c.clone()).collect()
    }

    pub(super) fn beside(&self, doc: DocId) -> Vec<Beside> {
        let mut there: Vec<Beside> =
            self.beside.iter().filter(|(b, deleted)| b.doc == doc && !deleted).map(|(b, _)| b.clone()).collect();
        there.sort_by_key(|b| b.place);
        there
    }

    pub(super) fn keep_beside(&mut self, it: Beside) -> Result<(), CoreError> {
        self.doc_mut(it.doc)?;
        match self.beside.iter_mut().find(|(b, _)| b.id == it.id) {
            Some((b, _)) => *b = it,
            None => self.beside.push((it, false)),
        }
        Ok(())
    }

    pub(super) fn mark_beside(&mut self, id: BesideId, deleted: bool) -> Result<DocId, CoreError> {
        let found = self.beside.iter_mut().find(|(b, _)| b.id == id).ok_or_else(|| not_found("remark"))?;
        found.1 = deleted;
        Ok(found.0.doc)
    }

    /// Like the store: nothing for an essay that is not there (any more).
    pub(super) fn where_stopped(&self, doc: DocId) -> Option<String> {
        self.stopped.get(&doc).filter(|_| self.docs.contains_key(&doc)).cloned()
    }

    pub(super) fn set_where_stopped(&mut self, doc: DocId, note: Option<String>) -> Result<(), CoreError> {
        self.doc_mut(doc)?;
        match note.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()) {
            Some(note) => self.stopped.insert(doc, note),
            None => self.stopped.remove(&doc),
        };
        Ok(())
    }

    pub(super) fn mark_cutting(&mut self, id: CuttingId, deleted: bool) -> Result<(), CoreError> {
        let found = self.cuttings.iter_mut().find(|(c, _)| c.id == id).ok_or_else(|| not_found("passage"))?;
        found.1 = deleted;
        Ok(())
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
        let mut opened = self.library.open(path, recovery)?;
        opened.sheet = self.begun_with(opened.meta.id).is_some();
        Ok(opened)
    }

    /// As in cb-core: what was saved needs no journal, and what could not be saved waits there. Text from before a crash
    /// that was in it becomes a version.
    pub(super) fn saving<T>(
        &mut self,
        doc: DocId,
        text: String,
        save: impl FnOnce(&mut Library, String) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        if let Some(doc) = self.library.known(doc).filter(|doc| !self.library.is_asked(*doc))
            && let Some(left) = self.recovery.item(doc).filter(|i| i.journal_text != text)
        {
            self.library.keep(doc, &left.journal_text, kept::UNSAVED)?;
        }
        let saved = save(&mut self.library, text.clone());
        if let Some(doc) = self.library.known(doc) {
            match &saved {
                Ok(_) => {
                    self.recovery.discard(doc);
                }
                Err(_) => self.recovery.keep(doc, self.library.path_of(doc)?, text),
            }
        }
        saved
    }

    /// The last session, without the essays and dialogues that are gone or in the trash.
    pub(super) fn session_now(&self) -> SessionState {
        let mut session = self.session.clone();
        let there = |tab: &mut TabState| match tab.kind.as_str() {
            TabState::ESSAY => tab.target.parse().ok().and_then(|d| self.library.known(d)).is_some_and(|doc| {
                tab.target = doc.to_string();
                self.library.path_of(doc).is_ok_and(|p| !self.library.in_trash(&p) && self.library.files.contains_key(&p))
            }),
            TabState::DIALOGUE => tab.target.is_empty() || tab.target.parse().is_ok_and(|d| self.dialogue_is_there(d)),
            _ => true,
        };
        session.keep_tabs(there);
        for u in &mut session.unsent {
            if let Some(said) = self.said_last(u.dialogue) {
                u.leave_out(said);
            }
        }
        session.unsent.retain(|u| !u.is_empty());
        session
    }

    /// One `DocMoved` per moved document; recovery slots and journals follow.
    pub(super) fn apply_moves(&mut self, moves: Moves, trashed: bool, fx: &mut Fx) {
        for (doc, from, to, title) in moves {
            self.recovery.moved(doc, to.clone());
            fx.emit(cb_types::CoreEvent::DocMoved {
                doc,
                from,
                to,
                title,
                trashed,
            });
        }
    }
}

fn good_name(name: &str) -> Result<String, CoreError> {
    folder_name(name).map_err(|why| refused("Choose another name", why))
}

/// The title of the document at `path`, when `stored` is the one kept for it.
fn title_at(path: &Path, stored: &str) -> String {
    let stem = path.file_stem().map_or_else(|| UNTITLED.to_owned(), |s| s.to_string_lossy().into_owned());
    title_for_file(&stem, Some(stored))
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

impl State {
    /// The fake never starts again, so a change stays asked for.
    pub(super) fn essays_folder(&self) -> cb_types::EssaysFolder {
        let (now, next) = (self.library.root.clone(), self.settings.library_dir.clone());
        let changes = now != next;
        cb_types::EssaysFolder { now, next: changes.then_some(next), moves: changes && self.essays_move, left: None }
    }
}
