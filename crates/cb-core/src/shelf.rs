//! The essays and their folders, as they lie on disk: the list for the sidebar, and what is done with folders.
//!
//! Nothing here opens a file to list it, for that would download one that is only in the cloud. An essay that was moved
//! outside the app is known again by its text: an essay's versions and notes must never end up with another text.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use cb_api::CoreError;
use cb_docs::{Library, LibraryNode};
use cb_store::{Docs, FoundDoc, ListedDoc};
use cb_types::title::{file_stem_for, is_untitled};
use cb_types::{CoreEvent, DocId, FolderContents, Shelf, ShelfEssay, ShelfFolder, Timestamp, folder_name};

use crate::api::{Ce as _, Core, word_count};
use crate::essays;
use crate::trash;

/// Files longer than this are listed by their names only; no essay is that long.
const LONGEST: u64 = 2 * 1024 * 1024;

/// What is kept between two looks.
#[derive(Default)]
pub(crate) struct Looking {
    /// One look at a time. The second one waits and reads the folder anew.
    one: tokio::sync::Mutex<()>,
    /// The folders that essays without a file are to be made in, by draft.
    places: Mutex<HashMap<DocId, PathBuf>>,
    /// One text is read for the search at a time.
    reading: tokio::sync::Mutex<()>,
    /// Which texts were read for it, and when the file was last changed then.
    read: Mutex<HashMap<DocId, Timestamp>>,
}

// ---- the list ----

/// A file in the essays folder.
struct Found {
    path: PathBuf,
    /// Its place in `Listing::folders`.
    folder: Option<u32>,
    changed: Timestamp,
    bytes: u64,
    /// Reading it would download it.
    in_the_cloud: bool,
}

/// The essays folder as it was a moment ago.
#[derive(Default)]
struct Listing {
    folders: Vec<ShelfFolder>,
    files: Vec<Found>,
    /// Folders nobody knows what is in.
    unread: Vec<PathBuf>,
}

impl Listing {
    fn add(&mut self, nodes: Vec<LibraryNode>, folder: Option<u32>) {
        for n in nodes {
            if n.is_dir {
                let ix = u32::try_from(self.folders.len()).unwrap_or(u32::MAX);
                if n.unread {
                    self.unread.push(n.path.clone());
                }
                self.folders.push(ShelfFolder {
                    path: n.path,
                    name: n.name,
                    parent: folder,
                    only_other_files: n.only_other_files,
                });
                self.add(n.children, Some(ix));
            } else {
                self.files.push(Found {
                    path: n.path,
                    folder,
                    changed: n.modified.unwrap_or_else(Timestamp::now),
                    bytes: n.bytes,
                    in_the_cloud: n.cloud_only,
                });
            }
        }
    }

    /// The files by what two spellings of a path have in common.
    fn by_key(&self) -> HashMap<String, usize> {
        self.files.iter().enumerate().map(|(ix, f)| (Docs::key(&f.path), ix)).collect()
    }
}

/// Work with files that may take a moment.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(work).await.map_err(|e| CoreError::internal(e.to_string()))
}

async fn list(c: &Core) -> Result<Listing, CoreError> {
    let library = c.library.clone();
    let tree = blocking(move || library.list()).await?.ce("The folder for essays can't be reached")?;
    let mut listing = Listing::default();
    listing.add(tree, None);
    Ok(listing)
}

async fn all(c: &Core) -> Result<Vec<ListedDoc>, CoreError> {
    c.store.docs().all().await.ce("Could not read the list of essays")
}

/// What became of an essay that is not in the listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum File {
    /// It is there: outside the essays folder, hidden, or in a folder that could not be read.
    There,
    /// Its place is there, and the file is not.
    Gone,
    /// The whole folder it was in is away, such as on another drive.
    Away,
}

/// Looks at the place itself, not in it.
fn look_at(path: &Path, libraries: &[Library], unread: &[PathBuf]) -> File {
    if unread.iter().any(|dir| Docs::path_after(path, dir, dir).is_some()) {
        return File::There;
    }
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let of = libraries.iter().find(|l| l.holds(path));
            if of.is_some_and(|l| l.root().is_dir()) { File::Gone } else { File::Away }
        }
        // One that can't be looked at is not gone.
        _ => File::There,
    }
}

fn libraries(c: &Core) -> Vec<Library> {
    std::iter::once(&c.library).chain(c.former_libraries()).cloned().collect()
}

/// What became of those of `rows` that are not in the listing.
async fn not_listed(c: &Core, listing: &Listing, rows: &[ListedDoc]) -> Result<HashMap<DocId, File>, CoreError> {
    let there = listing.by_key();
    let others: Vec<(DocId, PathBuf)> = rows
        .iter()
        .filter(|r| r.listed && !there.contains_key(&Docs::key(&r.meta.path)))
        .map(|r| (r.meta.id, r.meta.path.clone()))
        .collect();
    let (libraries, unread) = (libraries(c), listing.unread.clone());
    blocking(move || others.into_iter().map(|(doc, path)| (doc, look_at(&path, &libraries, &unread))).collect()).await
}

/// The files that the list does not have.
fn unknown<'a>(listing: &'a Listing, rows: &[ListedDoc]) -> Vec<&'a Found> {
    let known: HashSet<String> = rows.iter().map(|r| Docs::key(&r.meta.path)).collect();
    listing.files.iter().filter(|f| !known.contains(&Docs::key(&f.path))).collect()
}

/// Reads the essays folder and says what is in it. Essays that were moved or renamed outside the app are followed there,
/// and files that were put there become essays.
pub(crate) async fn look(c: &Arc<Core>) -> Result<Shelf, CoreError> {
    let _one = c.looking.one.lock().await;
    let listing = list(c).await?;
    let mut rows = all(c).await?;
    let mut followed = HashSet::new();
    let mut found_some = false;
    if !unknown(&listing, &rows).is_empty() {
        // Texts are read before anybody has to wait for it.
        let moved = moved_outside(c, &listing, &rows).await?;
        let _files = c.doc_files.lock().await;
        for m in moved {
            if follow_to(c, &m).await {
                followed.insert(m.doc);
            }
        }
        // Meanwhile an essay may have got its file, or been moved.
        rows = all(c).await?;
        let new: Vec<FoundDoc> = unknown(&listing, &rows)
            .into_iter()
            .filter(|f| f.path.is_file())
            .map(|f| FoundDoc {
                id: DocId::made_at(f.changed),
                path: f.path.clone(),
                title: essays::title_at(&f.path, None),
                changed_at: f.changed,
            })
            .collect();
        if !new.is_empty() {
            for d in new.iter().filter(|d| is_untitled(&d.title)) {
                essays::not_ours(c, d.id).await;
            }
            c.store.docs().list_found(new).await.ce("Could not add the essays found in the folder")?;
            found_some = true;
            rows = all(c).await?;
        }
    }
    if found_some || !followed.is_empty() {
        c.emit(CoreEvent::ListsChanged);
    }
    let others = not_listed(c, &listing, &rows).await?;
    let shelf = shelf(c, &listing, &rows, &others);
    read_for_search(c, &listing, &rows, &followed);
    Ok(shelf)
}

fn shelf(c: &Core, listing: &Listing, rows: &[ListedDoc], others: &HashMap<DocId, File>) -> Shelf {
    let there = listing.by_key();
    let folders: HashMap<String, u32> =
        listing.folders.iter().zip(0..).map(|(f, ix)| (Docs::key(&f.path), ix)).collect();
    let essay = |r: &ListedDoc, path: &Path, folder, exists| ShelfEssay {
        id: r.meta.id,
        title: essays::title_at(path, Some(&r.meta.title)),
        path: path.to_path_buf(),
        folder,
        exists,
    };
    let mut on_shelf: Vec<ShelfEssay> = rows
        .iter()
        .filter_map(|r| {
            let path = &r.meta.path;
            if let Some(file) = there.get(&Docs::key(path)).and_then(|ix| listing.files.get(*ix)) {
                return Some(essay(r, &file.path, file.folder, true));
            }
            let file = others.get(&r.meta.id)?;
            let folder = path.parent().and_then(|dir| folders.get(&Docs::key(dir)).copied());
            (!c.library_of(path).in_trash(path)).then(|| essay(r, path, folder, *file == File::There))
        })
        .collect();
    // The newest first.
    on_shelf.sort_by_key(|e| std::cmp::Reverse(e.id));
    Shelf { root: c.library.root().to_path_buf(), folders: listing.folders.clone(), essays: on_shelf }
}

// ---- essays that were moved outside the app ----

struct Moved {
    doc: DocId,
    from: PathBuf,
    to: PathBuf,
}

/// An essay whose file is gone.
struct Gone {
    doc: DocId,
    /// The name of its file, if that may tell that it is the same one.
    name: Option<String>,
    text: String,
}

/// A file that is new to the list.
struct Arrived {
    path: PathBuf,
    text: String,
}

/// The same for texts that differ only in line endings, a byte order mark or the empty lines at the end.
fn plain(text: &str) -> String {
    text.trim_start_matches('\u{FEFF}').replace('\r', "").trim_end().to_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The words that say what a text is about; every text has the short ones.
fn words(text: &str) -> HashSet<String> {
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 3);
    words.map(str::to_lowercase).collect()
}

/// Whether two texts have at least half their words in common.
fn alike(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let both = a.intersection(&b).count();
    both > 0 && both * 2 >= a.len().max(b.len())
}

/// Those that each fit the other alone.
fn alone(fits: &[(DocId, &Path)]) -> Vec<(DocId, PathBuf)> {
    let alone = fits.iter().filter(|(doc, path)| {
        fits.iter().filter(|f| f.0 == *doc).count() == 1 && fits.iter().filter(|f| f.1 == *path).count() == 1
    });
    alone.map(|(doc, path)| (*doc, path.to_path_buf())).collect()
}

/// Which of `new` are essays that are `gone`: first by their text, then by the name of the file where the texts are
/// alike. Only where each fits the other alone.
fn pair(gone: &[Gone], new: &[Arrived]) -> Vec<(DocId, PathBuf)> {
    let mut pairs = Vec::new();
    let (mut gone, mut new): (Vec<&Gone>, Vec<&Arrived>) = (gone.iter().collect(), new.iter().collect());
    let same_text = |g: &Gone, n: &Arrived| g.text == n.text;
    let same_name = |g: &Gone, n: &Arrived| g.name.as_ref() == Some(&name_of(&n.path)) && alike(&g.text, &n.text);
    let rounds: [&dyn Fn(&Gone, &Arrived) -> bool; 2] = [&same_text, &same_name];
    for same in rounds {
        let fits: Vec<(DocId, &Path)> =
            gone.iter().flat_map(|g| new.iter().filter(|n| same(g, n)).map(|n| (g.doc, n.path.as_path()))).collect();
        let sure = alone(&fits);
        gone.retain(|g| !sure.iter().any(|(doc, _)| *doc == g.doc));
        new.retain(|n| !sure.iter().any(|(_, path)| *path == n.path));
        pairs.extend(sure);
    }
    pairs
}

/// The essays whose files are somewhere else in the essays folder now. Reads only files that could be one of them.
async fn moved_outside(c: &Core, listing: &Listing, rows: &[ListedDoc]) -> Result<Vec<Moved>, CoreError> {
    let state = not_listed(c, listing, rows).await?;
    let gone: Vec<&ListedDoc> = rows.iter().filter(|r| state.get(&r.meta.id) == Some(&File::Gone)).collect();
    if gone.is_empty() {
        return Ok(Vec::new());
    }
    let ids = gone.iter().map(|r| r.meta.id).collect();
    let mut texts = c.store.docs().last_texts(ids).await.ce("Could not read the list of essays")?;
    let unknown = unknown(listing, rows);
    let mut missing = Vec::new();
    let mut sizes = Vec::new();
    let mut never_read = Vec::new();
    for r in &gone {
        let path = &r.meta.path;
        let Some(text) = texts.remove(&r.meta.id).map(|t| plain(&t)).filter(|t| !t.is_empty()) else {
            // Such as one that is only in the cloud. Nothing was done with it yet, so its name and the moment it was
            // last changed are enough.
            let same = |f: &&&Found| f.changed == r.meta.updated_at && name_of(&f.path) == name_of(path);
            never_read.extend(unknown.iter().filter(same).map(|f| (r.meta.id, f.path.as_path())));
            continue;
        };
        // What the text takes in a file, with either line ending and a few empty lines at the end.
        let (bytes, lines) = (text.len(), text.matches('\n').count());
        sizes.push(u64::try_from(bytes).unwrap_or(0)..=u64::try_from(bytes + lines + 64).unwrap_or(u64::MAX));
        // "Untitled" is the name of many, and one that was deleted has made room for another of its name.
        let named = !is_untitled(&essays::title_at(path, None)) && !c.library_of(path).in_trash(path);
        missing.push(Gone { doc: r.meta.id, name: named.then(|| name_of(path)), text });
    }
    let could_be = |f: &&Found| {
        let name = name_of(&f.path);
        !f.in_the_cloud
            && f.bytes <= LONGEST
            && (sizes.iter().any(|s| s.contains(&f.bytes)) || missing.iter().any(|g| g.name.as_ref() == Some(&name)))
    };
    let mut pairs = alone(&never_read);
    let paths: Vec<PathBuf> = unknown.into_iter().filter(could_be).map(|f| f.path.clone()).collect();
    let library = c.library.clone();
    let by_text = blocking(move || {
        let texts = paths.into_iter().filter_map(|path| Some((plain(&text_of(&library, &path)?), path)));
        let new: Vec<Arrived> =
            texts.filter(|(text, _)| !text.is_empty()).map(|(text, path)| Arrived { path, text }).collect();
        pair(&missing, &new)
    })
    .await?;
    pairs.retain(|(_, to)| !by_text.iter().any(|(_, other)| other == to));
    pairs.extend(by_text);
    Ok(pairs
        .into_iter()
        .filter_map(|(doc, to)| {
            let from = rows.iter().find(|r| r.meta.id == doc)?.meta.path.clone();
            Some(Moved { doc, from, to })
        })
        .collect())
}

/// The text of a file that is on this PC.
fn text_of(library: &Library, path: &Path) -> Option<String> {
    // It may have gone to the cloud since it was listed.
    if library.is_in_the_cloud(path) {
        return None;
    }
    library.read(path).map(|r| r.text).inspect_err(|e| tracing::warn!(%e, "an essay could not be read")).ok()
}

/// Records that an essay is in another place, if that is still so. The caller holds `doc_files`.
async fn follow_to(c: &Core, m: &Moved) -> bool {
    let docs = c.store.docs();
    let there_still = c.doc_meta(m.doc).await.is_ok_and(|meta| Docs::key(&meta.path) == Docs::key(&m.from))
        && look_at(&m.from, &libraries(c), &[]) == File::Gone
        && m.to.is_file()
        && matches!(docs.by_path(m.to.clone()).await, Ok(None));
    if there_still {
        tracing::info!(doc = %m.doc, "an essay was moved outside the app");
        essays::moved(c, m.from.clone(), m.to.clone(), None, false).await;
    }
    there_still
}

/// Looks for an essay whose file is gone, and records where it is now. The caller holds `doc_files`.
pub(crate) async fn follow(c: &Core, doc: DocId) -> bool {
    let looked = async {
        let listing = list(c).await?;
        moved_outside(c, &listing, &all(c).await?).await
    };
    match looked.await {
        Ok(moved) => match moved.iter().find(|m| m.doc == doc) {
            Some(m) => follow_to(c, m).await,
            None => false,
        },
        Err(e) => {
            tracing::warn!(%e, "an essay whose file is gone could not be looked for");
            false
        }
    }
}

// ---- the search ----

/// Reads the texts that the search does not have as they are, one after the other, while nobody waits.
fn read_for_search(c: &Arc<Core>, listing: &Listing, rows: &[ListedDoc], followed: &HashSet<DocId>) {
    let there = listing.by_key();
    let read = c.looking.read.lock().unwrap_or_else(PoisonError::into_inner);
    let next: Vec<(DocId, PathBuf, Timestamp)> = rows
        .iter()
        .filter_map(|r| {
            let f = listing.files.get(*there.get(&Docs::key(&r.meta.path))?)?;
            let is_new = f.changed > r.meta.updated_at
                || r.meta.word_count == 0
                || !r.in_search
                || followed.contains(&r.meta.id);
            let wanted = is_new && !f.in_the_cloud && (1..=LONGEST).contains(&f.bytes);
            (wanted && read.get(&r.meta.id) != Some(&f.changed)).then(|| (r.meta.id, f.path.clone(), f.changed))
        })
        .collect();
    drop(read);
    if next.is_empty() {
        return;
    }
    let c = Arc::clone(c);
    c.rt.clone().spawn(async move {
        let _one = c.looking.reading.lock().await;
        for (doc, path, changed) in next {
            if c.stopped.load(Ordering::Acquire) {
                return;
            }
            if let Err(e) = read_one(&c, doc, path, changed).await {
                tracing::warn!(%e, "the text of an essay could not be added to the search");
            }
        }
    });
}

fn last_changed(path: &Path) -> Option<Timestamp> {
    let at = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    Timestamp::try_from(at).ok()
}

async fn read_one(c: &Core, doc: DocId, path: PathBuf, changed: Timestamp) -> Result<(), CoreError> {
    let before = c.looking.read.lock().unwrap_or_else(PoisonError::into_inner).insert(doc, changed);
    if before == Some(changed) {
        return Ok(());
    }
    let (library, file) = (c.library.clone(), path.clone());
    let Some(text) = blocking(move || text_of(&library, &file)).await? else {
        // Another program has it open, or it is in the cloud: it is tried again at a later look.
        c.looking.read.lock().unwrap_or_else(PoisonError::into_inner).remove(&doc);
        return Ok(());
    };
    let _files = c.doc_files.lock().await;
    let meta = c.doc_meta(doc).await?;
    // Saved or moved meanwhile: the search has the newer text, or gets it at the next look.
    if Docs::key(&meta.path) != Docs::key(&path) || last_changed(&path) != Some(changed) {
        return Ok(());
    }
    let (title, words) = (essays::title_at(&meta.path, Some(&meta.title)), word_count(&text));
    c.store.docs().index_found(doc, title, text, words, changed).await.ce("Could not add the text")
}

// ---- what is done with folders ----

/// Whether `dir` is the trash folder, or one that was deleted.
fn is_trash(library: &Library, dir: &Path) -> bool {
    let trash = library.root().join(cb_docs::TRASH_DIR);
    Docs::path_after(dir, &trash, &trash).is_some()
}

/// Whether essays can be put in `dir`.
pub(crate) fn takes_essays(c: &Core, dir: &Path) -> bool {
    let ours = dir == c.library.root() || c.library.holds(dir);
    ours && !is_trash(&c.library, dir) && dir.is_dir()
}

/// The essay of this draft is to be made in `dir`.
pub(crate) fn draft_in(c: &Core, draft: DocId, dir: PathBuf) {
    c.looking.places.lock().unwrap_or_else(PoisonError::into_inner).insert(draft, dir);
}

/// Where the essay of this draft is made: in the folder it was begun in, or at the top level when that is gone.
pub(crate) fn place_of(c: &Core, draft: DocId) -> PathBuf {
    let dir = c.looking.places.lock().unwrap_or_else(PoisonError::into_inner).get(&draft).cloned();
    dir.filter(|dir| takes_essays(c, dir)).unwrap_or_else(|| c.library.root().to_path_buf())
}

/// The essay of this draft has its file, or never gets one.
pub(crate) fn placed(c: &Core, draft: DocId) {
    c.looking.places.lock().unwrap_or_else(PoisonError::into_inner).remove(&draft);
}

/// A folder is called `to` now: the essays begun in it, and what was deleted from it, belong there.
pub(crate) async fn folder_moved(c: &Core, from: &Path, to: &Path) {
    for dir in c.looking.places.lock().unwrap_or_else(PoisonError::into_inner).values_mut() {
        if let Some(now) = Docs::path_after(dir, from, to) {
            *dir = now;
        }
    }
    trash::follow_folder(c, from, to).await;
}

pub(crate) async fn contents(c: &Core, dir: PathBuf) -> Result<FolderContents, CoreError> {
    let library = c.library_of(&dir).clone();
    blocking(move || library.contents(&dir)).await?.ce("The folder could not be read")
}

fn shown_name(path: &Path) -> String {
    let name = if path.is_dir() { path.file_name() } else { path.file_stem() };
    name.map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Why `path` was not `done` with: renamed, moved, deleted.
pub(crate) fn refused(path: &Path, done: &str, e: &std::io::Error) -> CoreError {
    let title = format!("\u{201c}{}\u{201d} can't be {done}", shown_name(path));
    let why = if cb_docs::in_use(e) {
        let what = if path.is_dir() { "something in it" } else { "it" };
        format!("Another program is using {what}. Close it there, and try again.")
    } else if e.kind() == ErrorKind::NotFound {
        "It is no longer there.".to_owned()
    } else {
        e.to_string()
    };
    CoreError::new(title, why, true)
}

/// A folder there has the name of `folder` already. `dir` is the one it would be in.
fn taken(c: &Core, folder: &str, dir: &Path) -> CoreError {
    let place = (dir != c.library.root()).then(|| shown_name(dir));
    CoreError::name_taken(folder, place.as_deref())
}

fn good_name(name: &str) -> Result<String, CoreError> {
    folder_name(name).map_err(|why| CoreError::new("Choose another name", why, false))
}

/// The caller holds `doc_files`, as for what follows.
pub(crate) fn make_folder(c: &Core, parent: &Path, name: &str) -> Result<PathBuf, CoreError> {
    let name = good_name(name)?;
    if !takes_essays(c, parent) {
        return Err(CoreError::new("The folder could not be made", "The place for it is no longer there.", false));
    }
    let made = c.library.create_dir(parent, &name).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => taken(c, &name, parent),
        _ => CoreError::new("The folder could not be made", e.to_string(), true),
    })?;
    c.emit(CoreEvent::ListsChanged);
    Ok(made)
}

pub(crate) async fn rename(c: &Core, from: PathBuf, to_name: &str) -> Result<PathBuf, CoreError> {
    let library = c.library_of(&from);
    if from.is_dir() {
        let name = good_name(to_name)?;
        let to = library.rename(&from, &name).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => taken(c, &name, from.parent().unwrap_or(library.root())),
            _ => refused(&from, "renamed", &e),
        })?;
        if to == from {
            return Ok(to);
        }
        essays::moved(c, from, to.clone(), None, false).await;
        return Ok(to);
    }
    let to = library.retitle(&from, to_name).map_err(|e| refused(&from, "renamed", &e))?;
    essays::moved(c, from, to.clone(), Some(to_name.trim().to_owned()), false).await;
    essays::named_by_a_person(c, &to).await;
    Ok(to)
}

pub(crate) async fn move_to(c: &Core, from: PathBuf, to_dir: &Path) -> Result<PathBuf, CoreError> {
    let library = c.library_of(&from);
    if library.in_trash(&from) {
        return trash::bring_back(c, from, Some(to_dir)).await;
    }
    let not = |why: &str| {
        Err(CoreError::new(format!("\u{201c}{}\u{201d} can't be moved", shown_name(&from)), why, false))
    };
    if !library.holds(&from) || !(library.holds(to_dir) || library.root() == to_dir) {
        return not("It is kept outside the folder for essays.");
    }
    if is_trash(library, to_dir) || !to_dir.is_dir() {
        return not("The folder it should go to is no longer there.");
    }
    if Docs::path_after(to_dir, &from, &from).is_some() {
        return not("A folder can't go into itself.");
    }
    let mut to = library.move_to(&from, to_dir).map_err(|e| match e.kind() {
        ErrorKind::AlreadyExists => taken(c, &shown_name(&from), to_dir),
        _ => refused(&from, "moved", &e),
    })?;
    if to != from {
        // A number the file got on the way is not a name a person gave it, and it loses that where its own is free.
        let unnamed = essays::is_unnamed_at(c, &from).await;
        if let Ok(Some(meta)) = c.store.docs().by_path(from.clone()).await {
            let title = essays::title_at(&from, Some(&meta.title));
            if to.file_stem().is_some_and(|stem| stem.to_string_lossy() != file_stem_for(&title)) {
                to = library.retitle(&to, &title).unwrap_or(to);
            }
        }
        essays::moved(c, from, to.clone(), None, false).await;
        if unnamed {
            essays::named_by_the_app(c, &to).await;
        }
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIME: &str = "Time passes whether anybody watches or not, and presentism says only what exists now is real.";
    const DIVERS: &str = "Coral grows slowly; divers photographed reefs near Belize during several warm winters, happily.";

    fn gone(name: &str, text: &str) -> Gone {
        Gone { doc: DocId::new(), name: Some(name.to_lowercase()), text: text.to_owned() }
    }

    fn new(path: &str, text: &str) -> Arrived {
        Arrived { path: PathBuf::from(path), text: text.to_owned() }
    }

    #[test]
    fn an_essay_is_known_again_by_its_text() {
        let (a, b) = (gone("On time.md", TIME), gone("Reefs.md", DIVERS));
        // Two names were exchanged: the texts tell which is which.
        let pairs = pair(&[a, b], &[new(r"L\Reefs.md", TIME), new(r"L\On time.md", DIVERS)]);
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs.iter().map(|(_, to)| to.to_str().expect("a path")).collect::<Vec<_>>(), [
            r"L\Reefs.md",
            r"L\On time.md"
        ]);
    }

    #[test]
    fn a_name_alone_is_not_enough() {
        assert_eq!(pair(&[gone("Introduction.md", TIME)], &[new(r"L\Introduction.md", DIVERS)]), []);
        let more = format!("{TIME} Growing blocks disagree.");
        let g = gone("Introduction.md", TIME);
        let doc = g.doc;
        assert_eq!(pair(&[g], &[new(r"L\B\introduction.md", &more)]), [(doc, PathBuf::from(r"L\B\introduction.md"))]);
        assert_eq!(pair(&[gone("Introduction.md", TIME)], &[new(r"L\Other.md", &more)]), [], "another name");
        let untitled = Gone { name: None, ..gone("", TIME) };
        assert_eq!(pair(&[untitled], &[new(r"L\Untitled.md", &more)]), []);
    }

    #[test]
    fn two_that_fit_are_left_alone_unless_the_name_tells() {
        let two = [new(r"L\B\On time.md", TIME), new(r"L\B\On time - Copy.md", TIME)];
        let g = gone("On time.md", TIME);
        let doc = g.doc;
        assert_eq!(pair(&[g], &two), [(doc, PathBuf::from(r"L\B\On time.md"))]);
        assert_eq!(pair(&[gone("Duration.md", TIME)], &two), []);
        assert_eq!(pair(&[gone("A.md", TIME), gone("B.md", TIME)], &[new(r"L\C.md", TIME)]), []);
    }

    #[test]
    fn what_cannot_be_read_is_not_gone() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().join("essays");
        std::fs::create_dir_all(root.join("Locked")).expect("folders");
        let libraries = [Library::open(root.clone()).expect("library")];
        let essay = root.join("Locked").join("a.md");
        assert_eq!(look_at(&essay, &libraries, &[]), File::Gone);
        assert_eq!(look_at(&essay, &libraries, &[root.join("Locked")]), File::There);
        assert_eq!(look_at(&tmp.path().join("elsewhere.md"), &libraries, &[]), File::Away);
        std::fs::remove_dir_all(&root).expect("away");
        assert_eq!(look_at(&essay, &libraries, &[]), File::Away);
    }
}
