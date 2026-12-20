
# summary
Folders for essays are ordinary folders inside your essays folder, so Explorer and the app show the same thing. In the sidebar they sit under Essays, folded until you open one, and the app remembers which are open. Without folders, the sidebar looks as it does now. A small plus makes a folder or an essay right there. Drag essays and folders where you want them, or choose "Move to…" and type part of a folder's name. Moving and deleting can both be undone. A deleted folder goes to the trash whole, and if it holds other files you are asked first. Essays you put in, move or rename in Explorer appear when you come back to the window, with their versions wherever the app can recognise them.

# screens
SIDEBAR, at rest. Without any folder it has the same rows, heights and text as today.

```
Essays                       v
  > Book                          folder, folded
  v Metaphysics                   folder, open
      > Time
        Thisness
        On substance
    What is a cause?              loose essay
    On boredom
    Show all
Common Book
Dialogues                    >
```

Rows
- Folder row: 28 px, 13 px text, TEXT_NAV. A 14 px chevron (TEXT_MUTED) stands at x=18, so the folder name starts at x=36, exactly where essay titles start. No folder icon, no count. Long names are cut with an ellipsis and have a tooltip.
- Each level adds 14 px, for at most 6 levels. Deeper levels are shown at the sixth indent, so a name always has room.
- Inside a folder: its folders first, then its essays. Folders are in natural name order ("Chapter 2" before "Chapter 10"), essays newest first as today.
- Loose essays stand below the folders. "Show all" / "Show fewer" keeps its text and now counts loose essays only. A folder uses the same rule (10, then "Show all" at its indent). Folders themselves are never cut.
- An open folder with nothing in it shows one muted line, not focusable: "No essays yet".
- A folded folder that holds the essay in front has its name in TEXT_STRONG. Nothing unfolds by itself when an essay opens.
- A folder that holds files but no essay at any depth is not shown in the sidebar. It is listed in "Move to…". A completely empty folder is shown.
- Hidden, system, link and dot folders (.git, .obsidian, .trash) are never shown.

The "+"
- On "Essays" (left of the fold arrow) and on each folder row, a 20 px "+" appears on hover. Tooltip and spoken name: "New essay or folder". On "Essays" it is a Tab stop and shows itself when focused (same technique as ui/cb-ui-screens/src/essay.rs:592). On folder rows it is mouse only; the same items are in the row's menu.
- Its menu: "New essay", "New folder".

Right-click menus (also Shift+F10 or the Menu key)
- Essays: New essay · New folder | Newest first (check) · By name (check)
- Folder: New essay · New folder | Rename · Move to… · Show in Explorer | Delete
- Essay: Rename · Move to… · Delete. An essay whose file is missing: "Remove from list", as today.
- Several picked: Move to… · Delete

Naming in place. "New folder" opens a name box where the row will stand, parent unfolded, placeholder "Name of the folder", spoken name the same. Nothing is on disk until the name is kept.

```
  v Metaphysics
      [ Name of the folder        ]
        Thisness
```

Enter or clicking elsewhere keeps the name; Escape or an empty box leaves nothing behind. Renaming uses the same box with the name selected.

MOVE TO… (overlay, 560 px, looks like the Ctrl+P palette)

```
  Search folders
  ------------------------------------------
  No folder
  Book
  Metaphysics                 It is here
  Time                        Metaphysics
  Kant                        Book › Part 1
  ------------------------------------------
  New folder…
```

- Spoken name of the overlay: "Move “On time” to". For several: "Move 3 essays to".
- Muted text on the right is the parent path. The present place says "It is here" and can't be chosen. When a folder is being moved, it and the folders in it are left out.
- Typing filters by folder name and parent path. The last row becomes: New folder “Kant”. It makes the folder at the top level and moves there. "New folder…" without typing turns the search box into the name box.
- No match: only the "New folder" row is left.
- Up/Down, Enter, Escape as in the palette.

DRAGGING. The ghost is the title in a POPOVER box with a BORDER_STRONG border, as in the outline (essay/outline.rs in the editor lane). The folder under the pointer gets the SELECTED background. Over "Essays" or a loose essay, the "Essays" row is marked: that means out of all folders. Over an essay in a folder, that folder is marked. Places that can't take it show nothing.

STATUS BAR (right, for 60 s, as for deletions today)
- “On time” moved to “Time” · Undo
- “On time” moved out of “Time” · Undo
- 3 essays moved to “Time” · Undo
- “Time” and what is in it moved to trash · Undo. An empty folder: “Time” moved to trash · Undo
- 3 essays moved to trash · Undo

QUESTION BEFORE DELETING A FOLDER, only when it holds files that are not essays:

```
  Delete “Time”?
  Besides 4 essays it holds 2 other files. All of it goes
  to the trash and can be brought back.
                                   [Cancel]  [Delete]
```

One essay or file: "Besides 1 essay it holds 1 other file." No essay: "It holds 2 other files. All of it goes to the trash and can be brought back." Focus starts on Cancel.

ESSAY PAGE
- The "Essays ›" before the title becomes the innermost folder: "Time ›". Tooltip: "Essays › Metaphysics › Time". Clicking it opens the sidebar, unfolds to that folder and puts the keyboard on it. A loose essay keeps "Essays ›".
- The ⋯ menu gets "Move to…" under "Rename"; tooltip "Rename, move, versions, bibliography, export, print, delete".

CTRL+P
- New commands: "New folder" and, with an essay in front, "Move essay to…".
- Folder hits: Metaphysics, with "Folder" on the right. Enter shows it in the sidebar.
- An essay in a folder says "Essay in Metaphysics" instead of "Essay".

TRASH PAGE
- Folder row, second line: "Folder · 4 essays, 2 other files · deleted 3 May". Zero parts are left out; an empty one says "Empty folder".
- Deleting for good: Delete “Time” for good, with the 4 essays and 2 other files in it? This cannot be undone.
- "Empty trash" adds one sentence when a folder there has such files: "It also holds 2 files that are not essays."

MESSAGES (existing notice, 8 s)
- A folder name can't contain \ / : * ? " < > |
- Windows does not allow the name “con”. Choose another.
- A folder name can't start with a dot.
- There is already a folder called “Time” here.
- “Metaphysics” already has a folder called “Time”.
- “Time” can't be moved: another program is using something in it. (also "renamed", "deleted")
- The path would be longer than Windows allows. Choose a shorter name or another place.
- The folder for essays can't be reached.

Nothing new in Settings or Welcome.

# behaviour
FOLDING AND REMEMBERING
- Folders are folded at first. The open ones and the order ("Newest first" / "By name", for all folders at once) are kept with the session. Which lists are fully shown ("Show all") is not kept.
- The open set is rewritten when a folder is renamed or moved. Entries that no longer exist are dropped when the session is written.

MAKING
- "New essay" in a folder, Ctrl+N and the title-strip "+" open a draft page; its file is made with the first save, as today. Ctrl+N and the strip "+" use the folder of the essay in front, or no folder when something else is in front. A folder's "+" or menu uses that folder.
- If that folder is renamed or moved before the first save, the draft follows. If it is gone, the essay is made loose. The text is never refused for this.
- Folder names: at most 100 characters, outer spaces and trailing dots removed, no leading dot, no device names. Forbidden characters are refused as they are typed (InputState::validate) and again on Enter, with the notice. A taken name (compared without case) opens the box again with what was typed.
- New folders are never numbered: "Time 2" is not what was asked for.

RENAMING
- A folder: new name on disk and every essay path in it rewritten in one transaction; DocIds, versions, cuttings and notes stay. Changing only upper/lower case works (it does today). A taken name is refused.
- An essay: unchanged; a taken file name gets a number and the title stays as typed.

MOVING
- An essay whose file name is taken in the target gets a number ("On time 2.md") and keeps its title.
- A folder whose name is taken in the target is refused. Folders are never merged.
- A folder can't go into itself or one of its own folders. Moving to the present place does nothing and says nothing.
- An essay from outside the essays folder (opened from elsewhere, or left in a former essays folder) can be moved in. Across drives it is copied, compared, then the original removed (the rule of cb-docs relocate.rs `put`).
- Dragging: holding over a folded folder for 600 ms unfolds it; it folds again if the drop goes elsewhere. The list scrolls within 24 px of its top or bottom edge. Escape or letting go elsewhere cancels.
- Undo puts the things back into their old folder under their old file name, if still free. It is offered until the next move or deletion, or for 60 s.

AN OPEN ESSAY while it or its folder is renamed, moved or deleted
- Saves, moves and the shelf's matching all take `doc_files`, and user actions also take their turn in `essay_line`. So a save runs wholly before or after a move, and writes to the path the DocId has then. The tab, the caret, undo and unsaved text are untouched; only the breadcrumb changes (DocMoved).
- Deleting a folder: the tabs of its essays (and their History tabs) close. Their last words go into the file in the trash, as for one essay today. Undo brings the folder back and reopens those tabs.

DELETING AND BRINGING BACK
- Delete on a folder moves it whole to <essays folder>\.trash, one item. Other files in it go along untouched. The question appears only when there are such files, hidden ones included. For the question the folder is read at that moment, not taken from memory.
- Restore puts it where it was. Name taken: it gets a number. Old parent gone: it comes back at the top level (tested behaviour today). If the parent was renamed or moved meanwhile, it goes to the parent's new place (new).
- Deleting for good removes everything in the folder. The question names the numbers, counted when the question opens.
- An essay inside a trashed folder can't be taken out alone in the app. The folder is an ordinary one in Explorer.
- Failure in the middle: moving to the trash is one rename on the same drive, so it happens whole or not at all.

IN USE BY ANOTHER PROGRAM
- Windows refuses to rename a folder while a file in it is open without sharing. The existing retries (775 ms) stay; then the plain message, and nothing has changed. If one of several essays fails, the others move and the message names the one that did not.

LONG PATHS
- The app itself reads and writes long paths (cb-settings fsx.rs `wide`, verbatim from 248 units; std does it for the other calls). Explorer, Word and OneDrive often do not. So making, renaming and moving are refused when a folder path would exceed 247 UTF-16 units, or the longest file path in it 259, unless it was already that long and does not grow. Longer ones made elsewhere are shown and work.

ONEDRIVE
- Listing reads names and attributes only, never a file. A cloud-only essay is shown like any other, is renamed and moved without being downloaded, and is searchable by title only until it is opened once.
- Conflict copies appear as ordinary essays with the name OneDrive gave them.

CHANGES OUTSIDE THE APP
- No file watcher. The folder is read again at the start, after each own change and each time the window comes to the front.
- Essays whose file has gone are matched with files that are new: first by equal non-empty text (file against last saved text), then by equal file name. Only when exactly one candidate stands on each side. A match keeps its DocId and everything attached. No match: the new file is a new essay, and the old one stays listed in grey with "Remove from list", as today. Nothing is ever taken off the list or deleted because a file is missing.
- A copy made in Explorer is a new essay, because the original is still there.
- An essay that is open and was moved outside: the next save first looks where it went, then writes there. Without a match, today's rule stands (the file is written again at its old place). If its folder is gone, the folder is made again. That is done only inside an existing essays folder, never by making the essays folder itself.
- Essays folder not reachable (drive away, OneDrive off): the list stays as it was, nothing is matched, one message, no repetition until it was reachable again.
- The app never writes anything into folders besides essays: no index files, no hidden files. `.cb-tmp` files exist only for the moment of a save, as today.

KEYBOARD AND SCREEN READER
- The list is one Tab stop. Up/Down, Home/End walk; Right unfolds or goes to the first row inside; Left folds or goes to the folder above; Enter or Space opens an essay or folds/unfolds; letters jump to the next row starting with them.
- F2 renames, Delete deletes (same actions as today), Ctrl+Shift+N makes a folder beside the current row, Shift+F10 opens the menu.
- After a deletion the keyboard goes to the next row, else the one before. After a move or rename it stays with the thing. After Escape in a name box it returns to the row.
- Roles Tree and TreeItem, with level, position, set size, expanded and selected. The chevron is not announced separately. Moving works without dragging through "Move to…".

SEVERAL AT ONCE (last step)
- Ctrl+click and Ctrl+Space add or remove an essay, Shift+click and Shift+Up/Down a run. Only essays can be picked, not folders. Dragging one of them, "Move to…" and Delete act on all, with one Undo. A plain click, Escape or opening something clears the choice.

SPEED
- Rows are a flat list, rebuilt only when the shelf, the folding or the order changes, and only rows in view (and the current one) are drawn. Refreshes within 50 ms become one. An unchanged shelf causes no redraw. The listing stops at 20,000 files and folders and logs it.

CLOSING THE APP
- Nothing is pending. Folding is written with the session (1 s delay, and at quit, as today). A name box open at quit leaves nothing behind.

# data
NO MIGRATION. Folders live on disk only; the trash's origins are already JSON in app_meta ("library.trash"); folding is in the session. 0006 stays free.

crates/cb-types/src/shelf.rs (new)
```rust
/// The essays and their folders, as they lie on disk. Folders come parents first, in natural order.
pub struct Shelf { pub root: PathBuf, pub folders: Vec<ShelfFolder>, pub essays: Vec<ShelfEssay> }
pub struct ShelfFolder { pub path: PathBuf, pub name: String, pub parent: Option<u32>, pub only_other_files: bool }
pub struct ShelfEssay { pub id: DocId, pub title: String, pub path: PathBuf, pub folder: Option<u32>,
                        pub exists: bool, pub opened_at: Option<Timestamp> }
pub struct FolderContents { pub folders: u32, pub essays: u32, pub others: u32 }
/// "Chapter 2" before "Chapter 10"; without case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering
```
`parent` and `folder` are indexes into `Shelf::folders`; None = top level. All derive Clone, Debug, PartialEq, Serialize, Deserialize. Essays outside the present essays folder, or missing, are included if `last_opened_at` is set; they are loose unless their folder still exists. What is in the trash is not included.

crates/cb-types, changes
- events.rs: `CoreEvent::FolderMoved { from: PathBuf, to: PathBuf, trashed: bool }`, sent before the DocMoved of its essays, also for empty folders. `ListsChanged` also after `create_folder` and after a shelf look that found something.
- trash.rs: `TrashItem.holds: Option<FolderContents>` (#[serde(default)]), set for folders.
- ids.rs: `DocId::made_at(Timestamp) -> Self` (UUIDv7 from a given time). The list sorts by id, so old files found on disk must not stand above the newest essays.
- settings.rs, SessionState: `folders_open: Vec<String>` (relative to the essays folder, `\` separators), `essays_by_name: bool`. Both under the struct's serde default.

crates/cb-api/src/api.rs, new methods
```rust
/// Everything for the sidebar. Reads the folder, matches what moved outside, adds what is new.
fn shelf(&self) -> Pending<Shelf>;
/// Where the essay of this draft is made at its first save. A folder that is gone by then means the top level.
fn draft_in(&self, draft: DocId, dir: PathBuf) -> Pending<()>;
/// What a folder holds at any depth, hidden files included. Also for a folder in the trash.
fn folder_contents(&self, dir: PathBuf) -> Pending<FolderContents>;
```
Same signatures, stricter meaning
- `create_folder(parent, name)`: takes its turn and the lock; taken → `name_taken`; emits ListsChanged.
- `rename_path`: folder → refused when taken; essay → numbered, as today.
- `move_path(from, to_dir)`: folder → refused when taken; essay → numbered, title kept; from outside the essays folder → brought in.
- cb-api/src/lib.rs: `CoreError::name_taken(folder: &str, place: Option<&str>)`, `is_name_taken()`, built like `busy()`/`is_busy()`.

crates/cb-docs
- folders.rs (new): `Library::contents(&Path) -> io::Result<FolderContents>`; `Library::fits(from: Option<&Path>, to: &Path) -> io::Result<()>` (247/259 rule, walks `from`); `Library::take_in(from: &Path, dir: &Path)` (verified copy, via relocate.rs); `folder_name(&str) -> Result<String, NameProblem>` with `NameProblem::{Empty, Forbidden, LeadingDot, Device, TooLong}`.
- library.rs: `LibraryNode` and `RawEntry` get `modified: Option<Timestamp>` (the directory entry has it) and folders `only_other_files: bool`; `build_level` skips dot folders at every depth, sorts with `natural_cmp`, takes an entry budget; `move_to` uses `place()` for files and refuses for folders.

crates/cb-store/src/repo/docs.rs
```rust
pub async fn all(&self) -> Result<Vec<DocRow>, StoreError>;           // id, path, title, opened, updated, indexed
pub async fn list_new(&self, docs: Vec<NewDoc>) -> Result<Vec<DocMeta>, StoreError>; // one transaction
pub async fn body(&self, doc: DocId) -> Result<Option<String>, StoreError>;          // last indexed text, from doc_fts
```
A found file gets the id `DocId::made_at(modified)`, `last_opened_at = modified`, word count 0 until it is indexed.

crates/cb-core/src/shelf.rs (new)
```rust
pub(crate) async fn look(c: &Arc<Core>) -> Result<Shelf, CoreError>;
pub(crate) async fn follow(c: &Core, doc: DocId) -> Option<PathBuf>;  // one essay whose file is gone; caller holds doc_files
fn pair(gone: &[Gone], new: &[Found]) -> Vec<(DocId, PathBuf)>;      // pure, unit-tested
```
`look`: list in spawn_blocking without a lock; compare with `docs().all()`; if anything differs take `doc_files`, check again the paths concerned, pair (texts read only when something is gone, only files up to 2 MB that are on this PC), record moves through `essays::moved`, then `list_new`. Texts of new essays, and of files changed since `updated_at`, are indexed in one background task, one file at a time, never cloud-only ones. Only one `look` runs at a time; a second call waits for a fresh one. `Core.new_places: Mutex<HashMap<DocId, PathBuf>>` holds the drafts' folders.

ui/cb-ui-kit
- workspace.rs: `EssayRow` gets `folder: Option<u32>`; `Workspace.essays` stays a Vec, newest first, now complete. New field `tree: tree::Tree`.
- workspace/tree.rs: `struct Tree { folders: Vec<ShelfFolder>, open: BTreeSet<PathBuf>, by_name: bool, full: HashSet<Option<PathBuf>>, rows: Vec<Row>, current: Option<RowKey>, focus: FocusHandle, picked: BTreeSet<DocId> }`, `enum Row { Folder{ix, depth}, Essay{ix, depth}, More{folder, depth, full: bool}, Empty{depth}, NameBox{depth} }`, `fn rows(..) -> Vec<Row>` (pure, unit-tested).
- `pub struct NewEssayIn(pub Option<PathBuf>)`, a gpui Global set just before `open(Screen::Essay { doc: None })` and taken in `EssayScreen::new`, which calls `core.draft_in`. A global, because the workspace is borrowed while the page is built.
- Keymap, context "EssayRow": ctrl-shift-n → NewFolder; up, down, left, right, home, end, ctrl-space, shift-up, shift-down. F2 and Delete stay.

FAKE: the same rules in memory. `FakeScript.library` (cb-api/src/fake/mod.rs:68) already gives the tests their folders.

# ai


# steps
- [M] Rules on disk, and fake and core made to agree. cb-docs folders.rs (contents, length rule, folder names in plain words, take_in), move_to numbering files and refusing folders, dot folders skipped, natural order, modified time in the listing. natural_cmp and FolderContents in cb-types. CoreError::name_taken. The fake refuses taken folder names like the core. New conformance cases: a taken folder name is refused when made, renamed and moved; a taken essay name is numbered and the title stays.  (crates/cb-docs/src/{folders.rs new, library.rs, relocate.rs, lib.rs}, crates/cb-docs/tests/library.rs, crates/cb-types/src/{shelf.rs new, lib.rs}, crates/cb-api/src/lib.rs, crates/cb-api/src/fake/library.rs, crates/cb-api/src/conformance/cases.rs, crates/cb-api/tests/fake_library.rs)
- [M] Core behaviour of folders: create_folder and restore take their turn and the lock, FolderMoved, origins in the trash rewritten when a folder is renamed or moved, a trashed folder keeps its own name as title, holds on the trash list, draft_in and save_new in a folder, essays brought in from outside, plain in-use messages. Tests with a temporary folder: open essay moved during a save, draft whose folder is renamed or gone, restore into a renamed parent.  (crates/cb-api/src/api.rs, crates/cb-api/src/fake/{core_impl,library,trash,state}.rs, crates/cb-core/src/{api,essays,trash,lib}.rs, crates/cb-core/tests/folders.rs (new), crates/cb-types/src/{events,trash}.rs)
- [L] The shelf: listing, matching what moved outside, adding what is new with ids by age, indexing in the background, following one essay when its file is gone at a save, remaking its folder. list_essays (cb-core/src/api.rs:1522) is replaced by it at its two callers. Tests: move, rename and copy outside, ambiguous cases, unreachable root, cloud-only, 3,000 essays in 200 folders.  (crates/cb-core/src/{shelf.rs new, api, essays, versions, essays_folder, start, lib}.rs, crates/cb-store/src/repo/docs.rs, crates/cb-types/src/ids.rs, crates/cb-api/src/{api.rs, fake/shelf.rs new, fake/core_impl.rs}, crates/cb-core/tests/shelf.rs (new))
- [L] The tree in the sidebar: rows from the shelf, folding, remembering, order, 'Show all' per folder, only rows in view drawn, one Tab stop, arrows and letters, roles and levels, refresh gathered over 50 ms and when the window comes to the front, the list kept when reading fails.  (ui/cb-ui-kit/src/workspace/tree.rs (new), ui/cb-ui-kit/src/workspace.rs, ui/cb-ui-kit/src/workspace/session.rs, crates/cb-types/src/settings.rs, ui/cb-ui-screens/tests/folders.rs (new), ui/cb-ui-screens/tests/common/mod.rs)
- [M] Making and renaming in place: the '+', the three menus, the name box for folders with its refusals, new essay in a folder, Show in Explorer (cx.reveal_path), Ctrl+Shift+N.  (ui/cb-ui-kit/src/workspace/{tree,dialogues}.rs, ui/cb-ui-kit/src/{workspace,name_box}.rs, ui/cb-ui-screens/src/essay.rs (EssayScreen::new))
- [M] 'Move to…' with its search and 'New folder', Undo of a move in the status bar, the essay page's menu item, and the breadcrumb with the folder.  (ui/cb-ui-kit/src/move_to.rs (new), ui/cb-ui-kit/src/workspace/moving.rs (new), ui/cb-ui-kit/src/{workspace,lib}.rs, ui/cb-ui-screens/src/essay.rs)
- [M] Dragging an essay or a folder: ghost, marked target, unfolding after 600 ms, scrolling at the edges, Escape.  (ui/cb-ui-kit/src/workspace/{moving,tree}.rs)
- [M] Deleting a folder: the question when other files are in it, closing and reopening its tabs, Undo; the Trash page's line and questions for folders.  (ui/cb-ui-kit/src/workspace/{trash,dialogues}.rs, ui/cb-ui-kit/src/workspace.rs, ui/cb-ui-screens/src/trash.rs, ui/cb-ui-screens/tests/folders.rs)
- [S] Ctrl+P: folders by name, essays by their folder's name, 'Essay in …', the commands 'New folder' and 'Move essay to…'.  (ui/cb-ui-kit/src/palette.rs, ui/cb-ui-screens/src/essay.rs)
- [M] Picking several essays, for dragging, 'Move to…' and Delete, with one Undo.  (ui/cb-ui-kit/src/workspace/{tree,moving,trash}.rs)
- [M] The whole thing once: pictures in dark and light with no folders, a few, and three levels; timing with 3,000 essays; the app against a real folder, with moves made in Explorer and a file held open by another program; contracts.md and TODO.md brought up to date.  (ui/cb-ui-screens/tests/folders.rs, docs/contracts.md, docs/TODO.md)

# shared_files
- crates/cb-api/src/api.rs
- crates/cb-api/src/lib.rs
- crates/cb-api/src/fake/core_impl.rs
- crates/cb-api/src/fake/library.rs
- crates/cb-api/src/fake/state.rs
- crates/cb-api/src/fake/trash.rs
- crates/cb-api/src/fake/mod.rs
- crates/cb-api/src/conformance/cases.rs
- crates/cb-api/src/conformance/mod.rs
- crates/cb-api/tests/fake_library.rs
- crates/cb-core/src/api.rs
- crates/cb-core/src/essays.rs
- crates/cb-core/src/versions.rs (arrives with the words lane)
- crates/cb-core/src/trash.rs
- crates/cb-core/src/essays_folder.rs
- crates/cb-core/src/start.rs
- crates/cb-core/src/lib.rs
- crates/cb-docs/src/library.rs
- crates/cb-docs/src/relocate.rs
- crates/cb-docs/src/lib.rs
- crates/cb-docs/tests/library.rs
- crates/cb-store/src/repo/docs.rs
- crates/cb-types/src/lib.rs
- crates/cb-types/src/events.rs
- crates/cb-types/src/trash.rs
- crates/cb-types/src/ids.rs
- crates/cb-types/src/settings.rs
- ui/cb-ui-kit/src/workspace.rs
- ui/cb-ui-kit/src/workspace/session.rs
- ui/cb-ui-kit/src/workspace/dialogues.rs
- ui/cb-ui-kit/src/workspace/trash.rs
- ui/cb-ui-kit/src/palette.rs
- ui/cb-ui-kit/src/name_box.rs
- ui/cb-ui-kit/src/lib.rs
- ui/cb-ui-screens/src/essay.rs
- ui/cb-ui-screens/src/trash.rs
- ui/cb-ui-screens/tests/common/mod.rs
- ui/cb-ui-screens/tests/smoke.rs
- docs/contracts.md
- docs/TODO.md

# already_there
Line numbers are those of the working tree in C:\Users\evanp\Common Book, before the lanes are merged.

USABLE AS IT IS
- On disk: crates/cb-docs/src/library.rs: list 80, create 149, create_dir 177, rename 194, retitle 228, move_to 289, trash 333, require_inside 373, build_level 544, valid_name 624. Links and junctions are not followed, nothing is ever overwritten. trash.rs: put_back 31, delete_for_good 47.
- Core: crates/cb-core/src/api.rs: library_tree 840, new_doc (takes a folder already), create_folder, rename_path, move_path, trash_path, recent_docs (882 to 945). DocIds survive a folder rename: essays.rs `moved` 23 calls store docs.rs `move_path` 161.
- Trash: cb-core/src/trash.rs; `TrashKind::Folder` exists and the Trash page shows folders.
- Sidebar: ui/cb-ui-kit/src/workspace.rs: FIRST_ESSAYS 44, MOST_ESSAYS 46, EssayRow 189, delete_essay 401, undo_delete 434, rename_in_sidebar 479, refresh_lists 496, render_sidebar 798, render_essay_row 1030, render_status_right 1141, fold_button 1175. Name box: name_box.rs, and `name_row` in workspace/dialogues.rs.
- Essay page: the breadcrumb is the fixed text "Essays  ›" and the ⋯ menu follows it (ui/cb-ui-screens/src/essay.rs, about 927 and 950 to 975).
- Long paths: cb-settings/src/fsx.rs 82 and 372. gpui has `cx.reveal_path` (app.rs:2311) and `stop_active_drag` (app.rs:3274), and accesskit's Windows adapter passes on level, position, set size and expanded for TreeItem.

BUGS AND GAPS TO FIX WITH THIS
1. Files or folders put in from outside never appear. `list_essays` (cb-core/src/api.rs:1522) runs only after a restore (start.rs, `if since.is_some()`) and after the essays folder was changed (essays_folder.rs `finish` 95). The sidebar reads `recent_docs` only.
2. The sidebar knows 500 essays at most (workspace.rs:46); older ones can't be reached there.
3. `refresh_lists` (496) uses `unwrap_or_default`: one failed read empties the list.
4. `move_to` (library.rs:289) refuses an essay whose file name is taken, with a raw Windows text. Titles are kept apart from file names, so it can be numbered.
5. The fake numbers a taken folder name when a folder is made, renamed or moved (cb-api/src/fake/library.rs, create_folder 378, rename, move_to); the core refuses. crates/cb-api/tests/fake_library.rs (near 376 and 401) assert the fake's way. UI tests would pass where the app fails.
6. `create_folder` (cb-core/src/api.rs:882) takes neither `essay_line` nor `doc_files` and sends no event. Renaming, moving, deleting or restoring an empty folder sends none either (essays.rs `moved` reports essays only), so lists go stale. A folder with 500 essays sends 500 DocMoved, and each one reloads the lists (workspace.rs:352).
7. `save_new` (cb-core/src/essays.rs:68) always makes the file at the top level, so a new essay can't start in a folder.
8. Trash origins (cb-core/src/trash.rs, `Origin.was`) are not rewritten when a folder is renamed or moved: an essay deleted from it before then comes back at the top level.
9. `trash::throw_away` (44) keeps no title for a folder, so `list` (72) shows the numbered name ("Time 2") when the trash already held one called "Time".
10. `trash::restore` (113) takes `doc_files` but not its turn in `essay_line`, unlike the other path methods.
11. `delete_for_good` (cb-docs trash.rs:47) removes a folder with every other file in it, and the question on the page does not say so.
12. An essay moved outside while open is written again at the old place at the next save, which leaves two. If its folder is gone, the save fails, because `atomic_write` puts its temporary file beside it.
13. Essays outside the present essays folder: `move_path` and `trash_path` fail with "not inside the library" (`require_inside`, library.rs:373), unless they lie in a former one.
14. `.git`, `.obsidian` and the like are listed (`build_level` 544 skips only `.trash` at the top), and names sort "Chapter 10" before "Chapter 2".
15. `essays::retitled` (41) reads the file, which can download a cloud-only essay after a folder move.
16. If the database write fails after the files moved, `essays::moved` only logs it and the row keeps the old path. The shelf's matching repairs that at the next look.

# risks
- Wrong match after changes outside: an essay could get another one's versions and notes. Kept small by asking for equal non-empty text, or an equal file name, with exactly one candidate on each side. No text is lost either way, since files are only read.
- More essays than before: someone whose essays folder also holds other .md or .txt files will now see them in the sidebar. That follows from "folders on disk show here", but it is a visible change on first start. Folders start folded, so the effect is mostly on loose files.
- A very large folder chosen as the essays folder: capped at 20,000 entries and listed off the UI thread. The first look adds many rows and indexes them in the background.
- Merging: the words lane changes cb-core api.rs, essays.rs and store docs.rs; the reading lane workspace.rs and palette.rs; all lanes touch essay.rs. Start from the merged tree. The save and `follow` change must sit inside the words lane's "never overwrite what changed outside" check, not beside it.
- One Tab stop for the list changes today's Tab order, where every essay row is a stop. Existing tests that press Tab through the rows, or click at fixed places (smoke.rs, the right click at 80,180), need adjusting, because the sample script has folders. Give the common test window an empty `script.library` unless a test asks for folders, and check first which tests open the sample's files.
- A moving keyboard position with one focus handle must always have its row drawn, also when scrolled out of view; otherwise the keyboard falls out of the list.
- Relative picture links in an essay break when it changes folders, as they do in Explorer. Nothing rewrites the text, on purpose.
- Windows refuses to rename a folder while another program holds a file in it. OneDrive does this for moments while syncing; the retries cover most of it, the message the rest.
- Folders with other files only are not shown in the sidebar. Someone who expects to see them finds them in "Move to…" and in Explorer.

# left_out
- Colours, icons, pins, counts and an order by hand for folders.
- Tags, smart folders, settings per folder, folders for notes or dialogues.
- Merging two folders of the same name.
- Dragging files in from Explorer, dragging essays out, dragging tabs into folders.
- The Windows Recycle Bin: the app's own trash stays, so Undo and Restore work the same for everything.
- Taking a single essay out of a trashed folder.
- A file watcher. Reading again when the window comes to the front covers the case without a background service; a change made while the app is in front shows at the next look.
- Picking several folders at once.
- Templates or a set of standard folders: the app never makes a folder on its own, except to save an open essay whose folder has vanished.
- Anything with the AI, such as suggesting a folder.

# not_verified
- Nothing was built, run or tested; no code in the plan has been compiled. The user's real essays folder and database were not looked at, as instructed.
- How a screen reader on Windows announces the moving position with one focus handle. accesskit maps the roles and properties; I read that, I did not hear it.
- That the context menu opens by keyboard on the right row when the focus handle moves between rows. It opens on the element that has the focus, as I read the kit's code.
- InputState::validate on pasted text: whether it refuses the paste or trims it. The name is therefore checked again on Enter.
- Escape during a drag: `stop_active_drag` exists; whether the key reaches the workspace while the mouse is held is not tried.
- Speed with 3,000 essays in 200 folders. The plan avoids the known costs (a file check per essay, one refresh per event), but no time was measured.
- Real OneDrive behaviour: attributes of cloud-only folders, and renaming a folder while it syncs.
- `DocId::made_at` assumes the uuid crate version in use can build a v7 id from a given time with the features already enabled.
- Whether doc_fts holds the full last text for every essay, including those saved by older versions. Where it does not, matching falls back to the file name.
- The exact state after the lanes are merged. I read their changes separately. Line numbers will shift, and those given as "about" or "near" were not rechecked.
- The safe and talk lanes were not compared for overlaps in the files named here.
