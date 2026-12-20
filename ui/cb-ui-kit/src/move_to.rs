//! "Move to…": the folders to choose from, for an essay or a folder that is to be put somewhere else. It looks and works
//! like the command palette. Its last row makes a new folder at the top level and moves there.

use std::path::{Path, PathBuf};

use cb_types::{CoreEvent, Shelf, folder_name};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    Task, WeakEntity, Window, div,
};

use crate::shell;
use crate::theme::{c, colors, px};
use crate::workspace::{ScreenView, Workspace};

/// Folders drawn at once. Typing finds the others.
const MOST: usize = 200;

/// Asks where `what`, an essay's file or a folder, is to go, and has the workspace move it there.
pub fn open(what: PathBuf, window: &mut Window, cx: &mut App) {
    // Later, because the menu this is chosen from belongs to the workspace.
    window.defer(cx, move |window, cx| {
        let Some(ws) = Workspace::global(cx) else { return };
        let workspace = ws.downgrade();
        let view = cx.new(|cx| MoveTo::new(what, workspace, window, cx));
        let focus = view.read(cx).focus_handle(cx);
        ws.update(cx, |ws, cx| ws.show_overlay(ScreenView { view: view.into(), focus: Some(focus) }, window, cx));
    });
}

/// A folder that something can be moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    path: PathBuf,
    name: String,
    /// The folders it is in: "Book › Part 1". Empty at the top level.
    within: String,
    /// What is to be moved is in it already.
    here: bool,
}

/// Where `what` can go: the top level first, then the folders as the sidebar has them. A folder can't go into itself or
/// what is in it, so these are left out.
fn places(shelf: &Shelf, what: &Path) -> Vec<Place> {
    let is_here = |dir: &Path| what.parent() == Some(dir);
    let top = Place { path: shelf.root.clone(), name: "Essays".into(), within: String::new(), here: is_here(&shelf.root) };
    let folders = shelf.folders.iter().filter(|f| !f.path.starts_with(what)).map(|f| {
        let mut within = Vec::new();
        let mut above = f.parent;
        while let Some(folder) = above.and_then(|ix| shelf.folders.get(ix as usize)) {
            within.insert(0, folder.name.as_str());
            above = folder.parent;
        }
        Place { path: f.path.clone(), name: f.name.clone(), within: within.join(" › "), here: is_here(&f.path) }
    });
    std::iter::once(top).chain(folders).collect()
}

/// What `path` is called now that `from` is called `to`: that itself, or something in it. `None` for anything else.
#[must_use]
pub fn path_after(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let below = path.strip_prefix(from).ok()?;
    Some(if below.as_os_str().is_empty() { to.to_path_buf() } else { to.join(below) })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Row {
    Place(Place),
    /// Turns the search box into the box for a name.
    NameNew,
    /// Makes a folder of this name.
    New(String),
}

impl Row {
    fn label(&self) -> SharedString {
        match self {
            Row::Place(p) => p.name.clone().into(),
            Row::NameNew => "New folder…".into(),
            Row::New(name) => format!("New folder “{name}”").into(),
        }
    }
    fn detail(&self) -> SharedString {
        match self {
            Row::Place(p) if p.here => "It is here".into(),
            Row::Place(p) => p.within.clone().into(),
            _ => SharedString::default(),
        }
    }
    fn can_be_chosen(&self) -> bool {
        !matches!(self, Row::Place(p) if p.here)
    }
}

pub struct MoveTo {
    workspace: WeakEntity<Workspace>,
    what: PathBuf,
    /// What a person calls it.
    name: SharedString,
    input: Entity<InputState>,
    /// The folder for essays, once the folders are read.
    root: Option<PathBuf>,
    places: Vec<Place>,
    selected: usize,
    /// "New folder…" was chosen: what is typed is its name.
    naming: bool,
    /// A folder is being made.
    making: bool,
    problem: Option<SharedString>,
    list: ScrollHandle,
    _load: Task<()>,
    _subs: Vec<Subscription>,
}

impl MoveTo {
    fn new(what: PathBuf, workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search folders"));
        let typed = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::Change => {
                (this.selected, this.problem) = (0, None);
                this.list.scroll_to_item(0);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                if let Some(ix) = this.selected(&this.rows(cx)) {
                    this.choose(ix, window, cx);
                }
            }
            _ => {}
        });
        // An essay gets its name from its first line when it is saved, which may be only now.
        let moved = crate::events::subscribe(cx, |this: &mut Self, ev, cx| {
            let (CoreEvent::DocMoved { from, to, .. } | CoreEvent::FolderMoved { from, to, .. }) = ev else { return };
            let now = path_after(&this.what, from, to);
            if now.is_some() || matches!(ev, CoreEvent::FolderMoved { .. }) {
                this.what = now.unwrap_or_else(|| this.what.clone());
                this._load = Self::load(cx);
            }
        });
        let name = what.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        MoveTo {
            workspace,
            what,
            name: name.into(),
            input,
            root: None,
            places: Vec::new(),
            selected: 0,
            naming: false,
            making: false,
            problem: None,
            list: ScrollHandle::new(),
            _load: Self::load(cx),
            _subs: vec![typed, moved],
        }
    }

    /// Reads the folders.
    fn load(cx: &mut Context<Self>) -> Task<()> {
        let shelf = crate::core(cx).shelf();
        cx.spawn(async move |this, cx| {
            let shelf = shelf.await;
            this.update(cx, |this, cx| {
                match shelf {
                    Ok(shelf) => {
                        let essay = shelf.essays.iter().find(|e| e.path == this.what).map(|e| &e.title);
                        let folder = || shelf.folders.iter().find(|f| f.path == this.what).map(|f| &f.name);
                        if let Some(name) = essay.or_else(folder) {
                            this.name = name.clone().into();
                        }
                        this.places = places(&shelf, &this.what);
                        this.root = Some(shelf.root);
                    }
                    Err(e) => this.problem = Some(e.to_string().into()),
                }
                cx.notify();
            })
            .ok();
        })
    }

    /// The rows, top to bottom, with what stands on their right (tests).
    pub fn labels(&self, cx: &App) -> Vec<(SharedString, SharedString)> {
        self.rows(cx).iter().map(|r| (r.label(), r.detail())).collect()
    }

    /// What went wrong, as it is shown (tests).
    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    pub fn typed(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        // Nothing can be chosen before it is known what there is.
        if self.root.is_none() {
            return Vec::new();
        }
        let name = self.typed(cx).trim().to_owned();
        let wanted = name.to_lowercase();
        let matches = |p: &&Place| p.name.to_lowercase().contains(&wanted) || p.within.to_lowercase().contains(&wanted);
        let mut rows: Vec<Row> = Vec::new();
        if !self.naming {
            rows.extend(self.places.iter().filter(matches).take(MOST).cloned().map(Row::Place));
        }
        match (name.is_empty(), self.naming) {
            (false, _) => rows.push(Row::New(name)),
            (true, false) => rows.push(Row::NameNew),
            (true, true) => {}
        }
        rows
    }

    /// The row that Enter chooses.
    fn selected(&self, rows: &[Row]) -> Option<usize> {
        let can = |ix: &usize| rows.get(*ix).is_some_and(Row::can_be_chosen);
        Some(self.selected).filter(can).or_else(|| (0..rows.len()).find(can))
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let Some(from) = self.selected(&rows) else { return };
        let mut to = from;
        loop {
            to = (to as isize + delta).rem_euclid(rows.len() as isize) as usize;
            if rows[to].can_be_chosen() {
                break;
            }
        }
        self.selected = to;
        self.list.scroll_to_item(to);
        cx.notify();
    }

    fn choose(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows(cx).get(ix).filter(|r| r.can_be_chosen()).cloned() else { return };
        if self.making {
            return;
        }
        match row {
            Row::Place(p) => self.move_into(p.path, window, cx),
            Row::NameNew => {
                (self.naming, self.selected) = (true, 0);
                self.input.update(cx, |i, cx| {
                    i.set_placeholder("Name of the folder", window, cx);
                    i.focus(window, cx);
                });
                cx.notify();
            }
            Row::New(name) => self.make(&name, window, cx),
        }
    }

    /// Makes a folder at the top level and moves there. What was typed stays until that worked.
    fn make(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        cx.notify();
        let name = match folder_name(name) {
            Ok(name) => name,
            Err(why) => {
                self.problem = Some(why.into());
                return;
            }
        };
        (self.making, self.problem) = (true, None);
        let made = crate::core(cx).create_folder(root, name);
        cx.spawn_in(window, async move |this, cx| {
            let made = made.await;
            this.update_in(cx, |this, window, cx| {
                this.making = false;
                match made {
                    Ok(dir) => this.move_into(dir, window, cx),
                    Err(e) => {
                        this.problem = Some(if e.is_name_taken() { e.detail } else { e.to_string() }.into());
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    fn move_into(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ws) = self.workspace.upgrade() else { return };
        let what = self.what.clone();
        ws.update(cx, |ws, cx| {
            ws.close_overlay(window, cx);
            ws.move_into(what, dir, window, cx);
        });
    }
}

impl Focusable for MoveTo {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }
}

impl Render for MoveTo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.rows(cx);
        let selected = self.selected(&rows);
        let rows = rows.into_iter().enumerate().map(|(ix, row)| {
            let (label, detail, can, on) = (row.label(), row.detail(), row.can_be_chosen(), Some(ix) == selected);
            let name = if detail.is_empty() { label.clone() } else { format!("{label}, {detail}").into() };
            let el = div()
                .id(("move-to-row", ix))
                .role(Role::ListBoxOption)
                .aria_label(name)
                .aria_selected(on)
                .h(px(32.))
                .flex_none()
                .px(px(10.))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(16.))
                .rounded(px(6.))
                .child(div().min_w_0().truncate().text_color(c(if can { colors::TEXT } else { colors::TEXT_MUTED })).child(label))
                .child(shell::muted(detail).flex_none().max_w(px(280.)).truncate());
            let el = if on { el.bg(c(colors::SELECTED)) } else { el };
            if !can {
                return el;
            }
            el.cursor_pointer()
                .hover(|s| s.bg(c(colors::HOVER)))
                .on_click(cx.listener(move |this, _, window, cx| this.choose(ix, window, cx)))
        });
        let rows: Vec<_> = rows.collect();
        let box_name = if self.naming { "Name of the folder" } else { "Search folders" };
        div()
            .id("move-to")
            .role(Role::Group)
            .aria_label(format!("Move “{}” to", self.name))
            .w(px(560.))
            .max_h(px(420.))
            .flex()
            .flex_col()
            .rounded(px(12.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .p(px(8.))
            .gap(px(6.))
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                match ev.keystroke.key.as_str() {
                    "down" => this.move_selection(1, cx),
                    "up" => this.move_selection(-1, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(Input::new(&self.input).aria_label(box_name))
            .children(self.problem.clone().map(|text| {
                div()
                    .id("move-to-problem")
                    .role(Role::Alert)
                    .aria_label(text.clone())
                    .px(px(10.))
                    .text_size(px(12.5))
                    .text_color(c(colors::ERROR))
                    .child(text)
            }))
            .child(
                crate::scrolls(div().id("move-to-list").role(Role::ListBox).aria_label("Folders").flex().flex_col().children(rows))
                    .tracked(&self.list),
            )
    }
}

#[cfg(test)]
mod tests {
    use cb_types::ShelfFolder;

    use super::*;

    /// Book, Book\Part 1, Book\Part 1\Kant, Time.
    fn shelf() -> Shelf {
        let root = PathBuf::from("essays");
        let folder = |path: &str, parent| {
            let path = root.join(path);
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            ShelfFolder { path, name, parent, only_other_files: false }
        };
        let folders = vec![folder("Book", None), folder("Book/Part 1", Some(0)), folder("Book/Part 1/Kant", Some(1)), folder("Time", None)];
        Shelf { root: root.clone(), folders, essays: Vec::new() }
    }

    fn said(what: &str) -> Vec<String> {
        let places = places(&shelf(), &PathBuf::from("essays").join(what));
        places.iter().map(|p| format!("{}|{}|{}", p.name, p.within, if p.here { "here" } else { "" })).collect()
    }

    #[test]
    fn an_essay_can_go_anywhere_but_where_it_is() {
        assert_eq!(said("On time.md"), ["Essays||here", "Book||", "Part 1|Book|", "Kant|Book › Part 1|", "Time||"]);
        assert_eq!(said("Book/Part 1/On time.md")[..3], ["Essays||", "Book||", "Part 1|Book|here"]);
    }

    #[test]
    fn a_folder_can_not_go_into_itself() {
        assert_eq!(said("Book"), ["Essays||here", "Time||"]);
        assert_eq!(said("Book/Part 1"), ["Essays||", "Book||here", "Time||"]);
        // A name that only begins the same is another folder.
        assert_eq!(said("Boo").len(), 5);
    }

    #[test]
    fn a_path_follows_the_folders_above_it() {
        let after = |from: &str, to: &str| path_after(Path::new("essays/Book/Part 1"), Path::new(from), Path::new(to));
        assert_eq!(after("essays/Book", "essays/Kant").as_deref(), Some(Path::new("essays/Kant/Part 1")));
        assert_eq!(after("essays/Book/Part 1", "essays/One").as_deref(), Some(Path::new("essays/One")));
        assert_eq!(after("essays/Boo", "essays/Kant"), None);
    }
}
