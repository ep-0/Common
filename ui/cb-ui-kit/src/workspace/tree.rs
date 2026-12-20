//! The essays in the sidebar, in their folders. A folder here is a folder on disk, so Explorer shows the same. Without any
//! folder this is the plain list of the essays.

use std::collections::{BTreeSet, HashMap};

use cb_api::CoreError;
use cb_types::{RecentDoc, Shelf, ShelfFolder};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu};
use gpui_kit::{AnyElement, Div, KeyDownEvent, ScrollHandle, Stateful};

use super::dragging::{Chip, What};
use super::moving::DraggedEssay;
use super::*;

/// Essays listed in a folder, and below the folders, before "Show all".
const FIRST: usize = 10;
/// Essays drawn in one folder before "Show more", and how many more that shows.
const MOST: usize = 200;
/// How far in the rows of a folder stand, and how deep that still counts: a name always has room.
const STEP: f32 = 14.;
const DEEPEST: usize = 6;
/// The wait in which changes that come together are read as one.
const GATHER: Duration = Duration::from_millis(50);

/// A row that the keyboard can be on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum RowId {
    Folder(PathBuf),
    Essay(DocId),
    /// "Show all" of a folder, or of the essays that are in none.
    More(Option<PathBuf>),
}

enum Row {
    Folder(usize),
    Essay(usize),
    /// The name of a new folder is typed here.
    NewFolder(Option<PathBuf>),
    More(Option<PathBuf>, &'static str),
    /// An open folder with nothing in it.
    Empty,
}

/// What the sidebar knows of the folders.
#[derive(Default)]
pub(super) struct Tree {
    /// The folder for essays, once it was read.
    pub(super) root: Option<PathBuf>,
    pub(super) folders: Vec<ShelfFolder>,
    /// The ones that are unfolded, below the folder for essays. Those in the trash stay in here until the window closes,
    /// so they come back as they were.
    open: BTreeSet<PathBuf>,
    /// How many essays are shown where "Show all" was clicked.
    shown: HashMap<Option<PathBuf>, usize>,
    /// The rows as drawn last, top to bottom, and the place for the keyboard on each.
    rows: Vec<Option<RowId>>,
    focus: HashMap<RowId, FocusHandle>,
    /// The row that gets the keyboard as soon as it is there.
    pub(super) wanted: Option<RowId>,
    pub(super) scroll: ScrollHandle,
    /// The plus of "Essays", and the one whose menu is open.
    plus: Option<FocusHandle>,
    plus_open: Option<Option<PathBuf>>,
    /// The folder that a page without a file was begun in, by its view.
    pub(super) begun_in: HashMap<EntityId, PathBuf>,
    /// The essay opened last.
    last_opened: Option<DocId>,
    /// It was said that the folder for essays can't be reached.
    unreachable: bool,
    /// The lists are being read, and something has changed since that began.
    reading: bool,
    stale: bool,
}

impl Tree {
    /// What was unfolded when the app was last used.
    pub(super) fn open_again(&mut self, open: Vec<PathBuf>) {
        self.open = open.into_iter().collect();
    }

    fn below_root(&self, path: &Path) -> Option<PathBuf> {
        path.strip_prefix(self.root.as_ref()?).ok().map(Path::to_path_buf)
    }

    fn is_open(&self, folder: &Path) -> bool {
        self.below_root(folder).is_some_and(|p| self.open.contains(&p))
    }

    fn set_open(&mut self, folder: &Path, open: bool) {
        let Some(path) = self.below_root(folder) else { return };
        if open {
            self.open.insert(path);
        } else {
            self.open.remove(&path);
        }
    }

    /// The unfolded ones, for the next start: those that are there, or all of them as long as nobody could look.
    pub(super) fn to_remember(&self) -> Vec<PathBuf> {
        let there = |p: &PathBuf| match &self.root {
            Some(root) => self.folders.iter().any(|f| f.path == root.join(p)),
            None => true,
        };
        self.open.iter().filter(|p| there(p)).cloned().collect()
    }

    /// A folder is called something else now: what is known of it and of what is in it goes along. `after` gives the new
    /// path of one that changed.
    pub(super) fn follow(&mut self, trashed: bool, after: impl Fn(&Path) -> Option<PathBuf>) {
        if let Some(root) = self.root.clone() {
            let now = |p: PathBuf| match after(&root.join(&p)) {
                Some(n) => n.strip_prefix(&root).map_or(p, Path::to_path_buf),
                None => p,
            };
            self.open = std::mem::take(&mut self.open).into_iter().map(now).collect();
        }
        for dir in self.begun_in.values_mut() {
            if let Some(now) = after(dir) {
                *dir = now;
            }
        }
        if trashed {
            return;
        }
        let renamed = |p: PathBuf| after(&p).unwrap_or(p);
        let row = |id: RowId| match id {
            RowId::Folder(p) => RowId::Folder(renamed(p)),
            RowId::More(p) => RowId::More(p.map(renamed)),
            RowId::Essay(doc) => RowId::Essay(doc),
        };
        self.focus = std::mem::take(&mut self.focus).into_iter().map(|(id, h)| (row(id), h)).collect();
        self.rows = std::mem::take(&mut self.rows).into_iter().map(|id| id.map(row)).collect();
        self.wanted = self.wanted.take().map(row);
        self.shown = std::mem::take(&mut self.shown).into_iter().map(|(p, n)| (p.map(renamed), n)).collect();
        for f in &mut self.folders {
            if let Some(now) = after(&f.path) {
                f.name = now.file_name().map_or_else(|| f.name.clone(), |n| n.to_string_lossy().into_owned());
                f.path = now;
            }
        }
    }
}

/// What the lists are.
impl Workspace {
    /// The folders of the essays, parents first, as the sidebar knows them.
    pub fn folders(&self) -> &[ShelfFolder] {
        &self.tree.folders
    }

    /// Reads the sidebar's essays, folders and dialogues again. What changes at the same time is read once.
    pub fn refresh_lists(&mut self, cx: &mut Context<Self>) {
        self.tree.stale = true;
        if std::mem::replace(&mut self.tree.reading, true) {
            return;
        }
        // The first time there is nothing to show yet.
        let mut waits = self.tree.root.is_some();
        cx.spawn(async move |this, cx| {
            loop {
                if std::mem::replace(&mut waits, true) {
                    cx.background_executor().timer(GATHER).await;
                }
                let asked = this.update(cx, |ws, cx| {
                    ws.tree.stale = false;
                    let core = crate::core(cx);
                    let every = DialogueQuery { text: None, include_archived: false, offset: 0, limit: MOST_DIALOGUES };
                    // A few, because the file of the last one may be gone.
                    (core.list_dialogues(every), core.recent_docs(10), core.shelf())
                });
                let Ok((dialogues, recent, shelf)) = asked else { return };
                if let Ok(page) = dialogues.await {
                    let listed = page.items.into_iter().map(|d| (d.id, title_or_untitled(&d.title))).collect();
                    this.update(cx, |ws, cx| {
                        ws.recent_dialogues = listed;
                        cx.notify();
                    })
                    .ok();
                }
                let (recent, shelf) = (recent.await.unwrap_or_default(), shelf.await);
                let again = this.update(cx, |ws, cx| {
                    ws.shelf_read(shelf, &recent, cx);
                    ws.tree.reading = ws.tree.stale;
                    ws.tree.stale
                });
                if !again.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    /// A folder for essays that can't be reached is no empty one: the list stays as it was.
    fn shelf_read(&mut self, shelf: Result<Shelf, CoreError>, recent: &[RecentDoc], cx: &mut Context<Self>) {
        let shelf = match shelf {
            Ok(shelf) => shelf,
            Err(e) => {
                if !std::mem::replace(&mut self.tree.unreachable, true) {
                    self.refused(&e, cx);
                }
                return;
            }
        };
        self.tree.unreachable = false;
        self.tree.last_opened = recent.iter().find(|d| d.exists).map(|d| d.meta.id);
        let row = |e: cb_types::ShelfEssay| EssayRow {
            id: e.id,
            title: title_or_untitled(&e.title),
            path: e.path,
            exists: e.exists,
            folder: e.folder,
        };
        let essays: Vec<EssayRow> = shelf.essays.into_iter().map(row).collect();
        if self.essays != essays || self.tree.folders != shelf.folders || self.tree.root.as_ref() != Some(&shelf.root) {
            self.essays = essays;
            self.tree.folders = shelf.folders;
            self.tree.root = Some(shelf.root);
            cx.notify();
        }
    }

    /// The essay that was opened last, if it is still there.
    pub(super) fn last_opened(&self) -> Option<DocId> {
        let there = |id: &DocId| self.essays.iter().any(|e| e.id == *id && e.exists);
        self.tree.last_opened.filter(there).or_else(|| self.essays.iter().find(|e| e.exists).map(|e| e.id))
    }

    /// The folder of the essay in front: a new one is begun beside it.
    pub(super) fn folder_in_front(&self) -> Option<PathBuf> {
        let tab = self.active.and_then(|a| self.tabs.get(a))?;
        let Screen::Essay { doc } = &tab.screen else { return None };
        match doc.and_then(|doc| self.essays.iter().find(|e| e.id == doc)) {
            Some(essay) => {
                let dir = essay.path.parent()?;
                self.tree.folders.iter().find(|f| f.path == dir).map(|f| f.path.clone())
            }
            // It has no file yet, or only since a moment.
            None => self.tree.begun_in.get(&tab.view.view.entity_id()).cloned(),
        }
    }

    /// Opens a page for a new essay in `folder`, or in none.
    pub fn new_essay_in(&mut self, folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = &folder {
            self.tree.set_open(folder, true);
        }
        self.begin_essay(folder, window, cx);
    }

    /// The same without unfolding anything.
    pub(super) fn begin_essay(&mut self, folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        crate::new_in::set(folder.clone(), cx);
        let screen = Screen::Essay { doc: None };
        let view = build(&screen, window, cx);
        if let Some(folder) = folder {
            self.tree.begun_in.insert(view.view.entity_id(), folder);
        }
        let ix = self.add_tab(Tab::new(screen, view, cx), window, cx);
        self.activate(ix, window, cx);
    }

    fn show_essays(&mut self) {
        if !self.sidebar_shown {
            (self.sidebar_open, self.sidebar_forced) = (true, true);
        }
        self.essays_open = true;
    }

    /// Opens the sidebar at `folder` and puts the keyboard on it.
    pub fn show_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        self.show_essays();
        for dir in folder.ancestors() {
            self.tree.set_open(dir, true);
        }
        self.tree.wanted = Some(RowId::Folder(folder.to_path_buf()));
        cx.notify();
    }

    /// Unfolds a folder, or folds it.
    pub fn unfold(&mut self, folder: &Path, open: bool, cx: &mut Context<Self>) {
        self.tree.set_open(folder, open);
        cx.notify();
    }
}

/// Names of folders, typed in place.
impl Workspace {
    /// Asks for the name of a new folder where it is going to stand. Nothing is made before there is one.
    pub fn new_folder_in(&mut self, parent: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_focus_mode() {
            self.leave_focus_mode(window, cx);
        }
        self.show_essays();
        if let Some(parent) = &parent {
            self.tree.set_open(parent, true);
        }
        self.name_folder(Named::NewFolder(parent), "", "", window, cx);
    }

    /// Turns the folder's row into a text box.
    pub fn rename_folder_in_sidebar(&mut self, folder: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.tree.folders.iter().find(|f| f.path == folder).map(|f| f.name.clone()) else { return };
        self.name_folder(Named::Folder(folder.to_path_buf()), &name, &name, window, cx);
    }

    /// The text box for a folder that is called `was`, with `typed` in it.
    fn name_folder(&mut self, row: Named, was: &str, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| NameBox::for_folder(was, typed, window, cx));
        let (of, was) = (row.clone(), was.to_owned());
        let sub = cx.subscribe_in(&name, window, move |ws, _, ev: &NameBoxDone, window, cx| {
            ws.renaming = None;
            match ev.name.clone() {
                Some(name) => ws.keep_folder_name(of.clone(), &was, name, ev.by_key, window, cx),
                None if ev.by_key => ws.back_to_row(&of, window, cx),
                None => {}
            }
            cx.notify();
        });
        self.tree.wanted = None;
        self.renaming = Some((row, name, sub));
        cx.notify();
    }

    /// The keyboard goes back to the row a name was typed in, or to the folder that got no new one in it.
    fn back_to_row(&mut self, of: &Named, window: &mut Window, cx: &mut Context<Self>) {
        let (Named::Folder(folder) | Named::NewFolder(Some(folder))) = of else { return self.focus_page(window, cx) };
        // Not to the page meanwhile: the next key would be typed into it.
        window.focus(&self.focus, cx);
        self.tree.wanted = Some(RowId::Folder(folder.clone()));
        cx.notify();
    }

    /// Makes the folder, or renames it. A name it can't have comes back into the box, unless they went on elsewhere.
    fn keep_folder_name(
        &mut self,
        of: Named,
        was: &str,
        typed: String,
        by_key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match cb_types::folder_name(&typed) {
            Ok(name) => name,
            Err(why) => {
                self.tell(why, NoticeLevel::Warning, cx);
                if by_key {
                    self.name_folder(of, was, &typed, window, cx);
                }
                return;
            }
        };
        let core = crate::core(cx);
        let pending = match &of {
            Named::Folder(folder) => core.rename_path(self.place_now(folder.clone()), name),
            Named::NewFolder(parent) => {
                let parent = parent.clone().map(|p| self.place_now(p)).or_else(|| self.tree.root.clone());
                let Some(parent) = parent else { return };
                core.create_folder(parent, name)
            }
            Named::Essay(_) | Named::Dialogue(_) => return,
        };
        if by_key {
            window.focus(&self.focus, cx);
        }
        let was = was.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let done = pending.await;
            this.update_in(cx, |ws, window, cx| {
                let waits = by_key && ws.renaming.is_none() && ws.focus.is_focused(window);
                match done {
                    Ok(folder) => {
                        if waits {
                            ws.tree.wanted = Some(RowId::Folder(folder));
                        }
                        ws.refresh_lists(cx);
                        cx.notify();
                    }
                    Err(e) => {
                        ws.refused(&e, cx);
                        if waits && e.is_name_taken() {
                            ws.name_folder(of, &was, &typed, window, cx);
                        } else if waits {
                            ws.back_to_row(&of, window, cx);
                        }
                    }
                }
            })
            .ok();
        })
        .detach();
    }
}

/// The rows, and the keyboard on them.
impl Workspace {
    fn rows(&self) -> Vec<(Row, usize)> {
        let mut rows = Vec::new();
        if self.essays_open {
            let folders = self.tree.folders.len();
            let mut inside = vec![Vec::new(); folders + 1];
            for (ix, e) in self.essays.iter().enumerate() {
                let folder = e.folder.map(|f| f as usize).filter(|f| *f < folders);
                inside[folder.unwrap_or(folders)].push(ix);
            }
            self.rows_in(None, 0, &inside, &mut rows);
        }
        rows
    }

    /// The folders in `parent`, each with what is in it if it is unfolded, and below them the essays.
    fn rows_in(&self, parent: Option<usize>, depth: usize, inside: &[Vec<usize>], rows: &mut Vec<(Row, usize)>) {
        let path = parent.map(|p| self.tree.folders[p].path.clone());
        let before = rows.len();
        if self.renaming.as_ref().is_some_and(|r| r.0 == Named::NewFolder(path.clone())) {
            rows.push((Row::NewFolder(path.clone()), depth));
        }
        for (ix, f) in self.tree.folders.iter().enumerate() {
            let is_here = f.parent.map(|p| p as usize) == parent;
            // One with pictures only is of no use here. But an essay whose file is gone stays listed.
            if !is_here || (f.only_other_files && !self.essays.iter().any(|e| e.path.starts_with(&f.path))) {
                continue;
            }
            rows.push((Row::Folder(ix), depth));
            if self.tree.is_open(&f.path) {
                self.rows_in(Some(ix), depth + 1, inside, rows);
            }
        }
        let essays = &inside[parent.unwrap_or(self.tree.folders.len())];
        let shown = self.tree.shown.get(&path).copied().unwrap_or(FIRST);
        rows.extend(essays.iter().take(shown).map(|ix| (Row::Essay(*ix), depth)));
        if essays.len() > FIRST {
            let label = match shown {
                n if n >= essays.len() => "Show fewer",
                FIRST => "Show all",
                _ => "Show more",
            };
            rows.push((Row::More(path, label), depth));
        } else if parent.is_some() && rows.len() == before {
            rows.push((Row::Empty, depth));
        }
    }

    fn row_id(&self, row: &Row) -> Option<RowId> {
        match row {
            Row::Folder(ix) => Some(RowId::Folder(self.tree.folders[*ix].path.clone())),
            Row::Essay(ix) => Some(RowId::Essay(self.essays[*ix].id)),
            Row::More(folder, _) => Some(RowId::More(folder.clone())),
            Row::NewFolder(_) | Row::Empty => None,
        }
    }

    /// The rows under "Essays" as they read, with "v" before an open folder and ">" before a folded one (tests).
    pub fn rows_as_text(&self) -> Vec<String> {
        let text = |(row, depth): &(Row, usize)| {
            let words = match row {
                Row::Folder(ix) => {
                    let f = &self.tree.folders[*ix];
                    format!("{} {}", if self.tree.is_open(&f.path) { "v" } else { ">" }, f.name)
                }
                Row::Essay(ix) => self.essays[*ix].title.to_string(),
                Row::NewFolder(_) => "[name]".into(),
                Row::More(_, label) => (*label).into(),
                Row::Empty => "No essays yet".into(),
            };
            format!("{}{words}", "  ".repeat(*depth))
        };
        self.rows().iter().map(text).collect()
    }

    /// Keeps a place for the keyboard on each row. When the row it was on is gone, it goes to the one that stands there
    /// now.
    pub(super) fn follow_rows(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let place = |cx: &mut Context<Self>| cx.focus_handle().tab_index(0).tab_stop(true);
        if self.tree.plus.is_none() {
            self.tree.plus = Some(place(cx));
        }
        let rows: Vec<Option<RowId>> =
            if shown { self.rows().iter().map(|(row, _)| self.row_id(row)).collect() } else { Vec::new() };
        if rows != self.tree.rows {
            let has_keyboard = |id: &Option<RowId>| {
                id.as_ref().and_then(|id| self.tree.focus.get(id)).is_some_and(|h| h.is_focused(window))
            };
            let was_on = self.tree.rows.iter().position(has_keyboard);
            if let Some(at) = was_on.filter(|at| !rows.contains(&self.tree.rows[*at]) && self.renaming.is_none()) {
                let near = rows.iter().skip(at).chain(rows.iter().take(at).rev()).flatten().next();
                self.tree.wanted = self.tree.wanted.take().or_else(|| near.cloned());
            }
            for id in rows.iter().flatten() {
                if !self.tree.focus.contains_key(id) {
                    self.tree.focus.insert(id.clone(), place(cx));
                }
            }
            let there: std::collections::HashSet<&RowId> = rows.iter().flatten().collect();
            self.tree.focus.retain(|id, _| there.contains(id));
            self.tree.rows = rows;
        }
        if self.tree.wanted.as_ref().is_some_and(|id| self.tree.focus.contains_key(id))
            && let Some(id) = self.tree.wanted.take()
        {
            // Once the row is drawn.
            cx.defer_in(window, move |ws, window, cx| ws.focus_row(&id, window, cx));
        }
    }

    fn focus_row(&mut self, id: &RowId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(handle) = self.tree.focus.get(id).cloned() else { return };
        window.focus(&handle, cx);
        if let Some(at) = self.tree.rows.iter().position(|r| r.as_ref() == Some(id)) {
            // "Essays" stands above them.
            self.tree.scroll.scroll_to_item(at + 1);
        }
        cx.notify();
    }

    /// The arrow keys on a row: up and down the list, right into a folder, left out of it.
    fn row_key(&mut self, id: &RowId, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() {
            return;
        }
        let rows: Vec<RowId> = self.tree.rows.iter().flatten().cloned().collect();
        let Some(at) = rows.iter().position(|r| r == id) else { return };
        let is_open = matches!(id, RowId::Folder(f) if self.tree.is_open(f));
        let to = match (ev.keystroke.key.as_str(), id) {
            ("down", _) => rows.get(at + 1),
            ("up", _) => at.checked_sub(1).and_then(|ix| rows.get(ix)),
            ("home", _) => rows.first(),
            ("end", _) => rows.last(),
            ("right", RowId::Folder(_)) if is_open => rows.get(at + 1),
            ("right", RowId::Folder(folder)) => {
                self.unfold(folder, true, cx);
                None
            }
            ("left", RowId::Folder(folder)) if is_open => {
                self.unfold(folder, false, cx);
                None
            }
            ("left", _) => {
                let above = match id {
                    RowId::Folder(folder) => folder.parent(),
                    RowId::Essay(doc) => self.essays.iter().find(|e| e.id == *doc).and_then(|e| e.path.parent()),
                    RowId::More(folder) => folder.as_deref(),
                };
                rows.iter().find(|r| matches!(r, RowId::Folder(f) if Some(f.as_path()) == above))
            }
            _ => return,
        };
        cx.stop_propagation();
        if let Some(to) = to {
            self.focus_row(to, window, cx);
        }
    }
}

/// How it looks.
impl Workspace {
    /// The rows under "Essays". `on` is the essay in front.
    pub(super) fn render_essay_rows(&self, on: Option<DocId>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let front = on.and_then(|id| self.essays.iter().find(|e| e.id == id)).map(|e| e.path.clone());
        let mut drawn = Vec::new();
        for (row, depth) in self.rows() {
            let indent = STEP * depth.min(DEEPEST) as f32;
            drawn.push(match row {
                Row::Folder(ix) => self.render_folder_row(ix, indent, front.as_deref(), cx),
                Row::Essay(ix) => {
                    let e = &self.essays[ix];
                    self.render_essay_row(ix, e, indent, on == Some(e.id), cx)
                }
                Row::NewFolder(parent) => match self.render_name_row_at(Named::NewFolder(parent), indent) {
                    Some(name) => name,
                    None => continue,
                },
                Row::More(folder, label) => self.render_more_row(folder, label, indent, cx),
                Row::Empty => {
                    let line = shell::muted("No essays yet").h(px(28.)).flex_none().pl(px(36. + indent));
                    line.flex().items_center().into_any_element()
                }
            });
        }
        drawn
    }

    /// Makes a row of the list a place for the keyboard, with the arrow keys.
    pub(super) fn on_list(&self, row: Stateful<Div>, id: RowId, cx: &mut Context<Self>) -> Stateful<Div> {
        let row = match self.tree.focus.get(&id) {
            Some(handle) => row.track_focus(handle),
            None => row,
        };
        row.on_key_down(cx.listener(move |ws, ev: &KeyDownEvent, window, cx| ws.row_key(&id, ev, window, cx)))
    }

    fn render_more_row(
        &self,
        folder: Option<PathBuf>,
        label: &'static str,
        indent: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id: SharedString = match &folder {
            Some(folder) => format!("nav-all-essays {}", folder.display()).into(),
            None => "nav-all-essays".into(),
        };
        let of = folder.clone();
        let row = shell::nav_row(id, None, label, false, true, cx.listener(move |ws, _, _, cx| {
            let shown = ws.tree.shown.entry(of.clone()).or_insert(FIRST);
            *shown = match (label, *shown) {
                ("Show fewer", _) => FIRST,
                (_, FIRST) => MOST,
                (_, n) => n + MOST,
            };
            cx.notify();
        }));
        let row = row.pl(px(36. + indent)).text_color(c(colors::TEXT_MUTED));
        self.on_list(row, RowId::More(folder), cx).into_any_element()
    }

    /// One folder, or the text box its name is changed in. A click unfolds it or folds it.
    fn render_folder_row(&self, ix: usize, indent: f32, front: Option<&Path>, cx: &mut Context<Self>) -> AnyElement {
        let f = &self.tree.folders[ix];
        if let Some(name) = self.render_name_row_at(Named::Folder(f.path.clone()), indent) {
            return name;
        }
        let (path, name, open) = (f.path.clone(), SharedString::from(f.name.clone()), self.tree.is_open(&f.path));
        // The essay in front is in there, out of sight.
        let holds_front = !open && front.is_some_and(|essay| essay.starts_with(&path));
        let group: SharedString = format!("folder-row-{ix}").into();
        let me = cx.entity().downgrade();
        let (renamed, deleted, folded) = (path.clone(), path.clone(), path.clone());
        let row = shell::pressable(div().id(("nav-folder", ix)), Role::Button, name.clone())
            .aria_expanded(open)
            .group(group.clone())
            .h(px(28.))
            .flex_none()
            .pl(px(18. + indent))
            .pr(px(8.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .rounded(px(6.))
            .text_size(px(13.))
            .text_color(c(if holds_front { colors::TEXT_STRONG } else { colors::TEXT_NAV }))
            .hover(|s| s.bg(c(colors::HOVER)))
            .child(shell::icon(
                if open { IconName::ChevronDown } else { IconName::ChevronRight },
                14.,
                colors::TEXT_MUTED,
            ))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(self.render_plus(Some(path.clone()), group, false, cx))
            .key_context(ESSAY_ROW_CONTEXT)
            .on_action(cx.listener(move |ws, _: &RenameRow, window, cx| ws.rename_folder_in_sidebar(&renamed, window, cx)))
            .on_action(cx.listener(move |ws, _: &DeleteRow, window, cx| ws.delete_folder(deleted.clone(), window, cx)))
            .on_click(cx.listener(move |ws, _, _, cx| ws.unfold(&folded, !open, cx)));
        let row = self.takes_essays(row, Some(path.clone()), cx);
        self.on_list(row, RowId::Folder(path.clone()), cx)
            .context_menu(move |menu, _, _| {
                let act = |label: &'static str, f: fn(&mut Workspace, PathBuf, &mut Window, &mut Context<Workspace>)| {
                    let (me, path) = (me.clone(), path.clone());
                    PopupMenuItem::new(label).on_click(move |_, window, cx| {
                        me.update(cx, |ws, cx| f(ws, path.clone(), window, cx)).ok();
                    })
                };
                let (there, moving) = (path.clone(), path.clone());
                new_items(menu, &me, Some(path.clone()))
                    .separator()
                    .item(act("Rename", |ws, path, window, cx| ws.rename_folder_in_sidebar(&path, window, cx)))
                    .item(PopupMenuItem::new("Move to…").on_click(move |_, window, cx| ask_where(moving.clone(), window, cx)))
                    .item(PopupMenuItem::new("Show in Explorer").on_click(move |_, _, cx| cx.reveal_path(&there)))
                    .separator()
                    .item(act("Delete", |ws, path, window, cx| ws.delete_folder(path, window, cx)))
            })
            .into_any_element()
    }

    /// The quiet plus of a folder, or of "Essays": it shows when its row is pointed at, or when the keyboard is on it.
    fn render_plus(
        &self,
        folder: Option<PathBuf>,
        group: SharedString,
        has_focus: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_open = self.tree.plus_open.as_ref() == Some(&folder);
        let id: SharedString = format!("new-in-{group}").into();
        let button = Button::new(id).icon(IconName::Plus).xsmall().ghost().tooltip("New essay or folder");
        let button = match &self.tree.plus {
            Some(handle) if folder.is_none() => button.track_focus(handle),
            // In a folder's row it is for the mouse: the menu of the row has the same.
            _ => button.tab_stop(false),
        };
        let me = cx.entity().downgrade();
        let (opened, whose) = (me.clone(), folder.clone());
        let button = button.dropdown_menu(move |menu, _, _| new_items(menu, &me, folder.clone()));
        div()
            .id("plus")
            .flex_none()
            .opacity(if is_open || has_focus { 1. } else { 0. })
            .group_hover(group, |s| s.opacity(1.))
            // The row it sits on has a click of its own.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(button.on_open_change(move |open, _, cx| {
                let now = open.then(|| whose.clone());
                let says = opened.update(cx, |ws, cx| {
                    ws.tree.plus_open = now;
                    cx.notify();
                });
                says.ok();
            }))
    }

    /// The end of the "Essays" row: its plus, and the arrow that folds the list.
    pub(super) fn render_essays_end(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let has_focus = self.tree.plus.as_ref().is_some_and(|p| p.contains_focused(window, cx));
        let fold = fold_button("fold-essays", "essays", self.essays_open, cx.listener(|ws, _, _, cx| {
            ws.essays_open = !ws.essays_open;
            cx.notify();
        }));
        let plus = self.render_plus(None, "essays-row".into(), has_focus, cx);
        div().flex_none().flex().flex_row().items_center().gap(px(2.)).child(plus).child(fold)
    }

    /// An essay dropped on `row` goes into `folder`, or out of the one it is in.
    pub(super) fn takes_essays(&self, row: Stateful<Div>, folder: Option<PathBuf>, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.tree.folders.is_empty() {
            return row;
        }
        let here = folder.clone();
        row.drag_over::<DraggedEssay>(move |s, dragged, _, _| {
            if dragged.folder == here { s } else { s.bg(c(colors::SELECTED)) }
        })
        .on_drop(cx.listener(move |ws, dragged: &DraggedEssay, window, cx| {
            ws.drop_essay(dragged.doc, folder.clone(), window, cx)
        }))
    }

    /// An essay can be taken hold of and put on a side, or in a folder if there is one.
    pub(super) fn can_be_dragged(&self, row: Stateful<Div>, e: &EssayRow, cx: &mut Context<Self>) -> Stateful<Div> {
        if !e.exists {
            return row;
        }
        let folder = e.folder.and_then(|f| self.tree.folders.get(f as usize)).map(|f| f.path.clone());
        let (doc, title) = (e.id, e.title.clone());
        let me = cx.entity().downgrade();
        row.on_drag(DraggedEssay { doc, folder }, move |_, grip, window, cx| {
            me.update(cx, |ws, cx| ws.take_hold(What::Essay(doc), window, cx)).ok();
            cx.new(|_| Chip::new(IconName::FileText, title.clone(), grip))
        })
        .on_drop(cx.listener(move |ws, dragged: &DraggedEssay, window, cx| {
            // Let go where it was taken hold of, it was a click.
            if ws.let_go_at_once(window) && dragged.doc == doc {
                ws.open(Screen::Essay { doc: Some(doc) }, window, cx);
            }
        }))
    }
}

/// "New essay" and "New folder", in `folder`.
pub(super) fn new_items(menu: PopupMenu, me: &WeakEntity<Workspace>, folder: Option<PathBuf>) -> PopupMenu {
    let act = |label: &'static str, f: fn(&mut Workspace, Option<PathBuf>, &mut Window, &mut Context<Workspace>)| {
        let (me, folder) = (me.clone(), folder.clone());
        PopupMenuItem::new(label).on_click(move |_, window, cx| {
            me.update(cx, |ws, cx| f(ws, folder.clone(), window, cx)).ok();
        })
    };
    menu.item(act("New essay", Workspace::new_essay_in)).item(act("New folder", Workspace::new_folder_in))
}

/// "Move to…". Later, because the menu is still closing and gives the keyboard back.
pub(super) fn ask_where(what: PathBuf, window: &mut Window, cx: &mut App) {
    window.defer(cx, move |window, cx| crate::move_to::open(what, window, cx));
}
