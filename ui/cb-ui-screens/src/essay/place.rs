//! The folder an essay is in, which stands before its title.

use std::path::{Path, PathBuf};

use cb_types::DocId;
use cb_ui_kit::move_to::path_after;
use cb_ui_kit::shell;
use cb_ui_kit::theme::px;
use cb_ui_kit::workspace::Workspace;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, Window, div,
};

use super::EssayScreen;

/// Where the essay is as long as its file does not tell.
#[derive(Default)]
pub(super) struct Place {
    /// The folder for essays, once it is known.
    root: Option<PathBuf>,
    /// The folder a new essay was begun in.
    begun_in: Option<PathBuf>,
}

/// The names of the folders that lead to `dir`. None for one that the sidebar doesn't show, such as the trash.
fn names(root: &Path, dir: &Path) -> Vec<String> {
    let below = dir.strip_prefix(root).unwrap_or(Path::new(""));
    let names: Vec<String> = below.iter().map(|n| n.to_string_lossy().into_owned()).collect();
    if names.iter().any(|n| n.starts_with('.')) { Vec::new() } else { names }
}

impl EssayScreen {
    /// Finds out where the essay is. One that is new is begun in the folder that was said last, and the core is told
    /// before anything is saved.
    pub(super) fn place_it(draft: Option<DocId>, cx: &mut Context<Self>) -> Place {
        let core = cb_ui_kit::core(cx);
        let folder = core.essays_folder();
        cx.spawn(async move |this, cx| {
            // Without it the essay stands under "Essays".
            let Ok(folder) = folder.await else { return };
            this.update(cx, |s, cx| {
                s.place.root = Some(folder.now);
                cx.notify();
            })
            .ok();
        })
        .detach();
        let begun_in = draft.and_then(|_| cb_ui_kit::new_in::take(cx));
        if let (Some(draft), Some(dir)) = (draft, &begun_in) {
            let told = core.draft_in(draft, dir.clone());
            cx.spawn(async move |_, _| told.await.ok()).detach();
        }
        Place { root: None, begun_in }
    }

    /// The core follows this for an essay without a file as well. One with a file is told of by itself.
    pub(super) fn folder_moved(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        if let Some(now) = self.place.begun_in.as_deref().and_then(|dir| path_after(dir, from, to)) {
            self.place.begun_in = Some(now);
            cx.notify();
        }
    }

    fn dir(&self) -> Option<&Path> {
        match &self.doc {
            Some(doc) => doc.path.parent(),
            None => self.place.begun_in.as_deref(),
        }
    }

    /// The folders the essay is in, the outermost first. Empty at the top level.
    pub fn folders(&self) -> Vec<String> {
        self.place.root.as_deref().zip(self.dir()).map(|(root, dir)| names(root, dir)).unwrap_or_default()
    }

    /// "Time ›", before the title. A click shows the folder in the sidebar. On a `narrow` page the title needs more of the
    /// room.
    pub(super) fn render_place(&self, narrow: bool) -> Option<AnyElement> {
        let folders = self.folders();
        let Some((name, dir)) = folders.last().cloned().zip(self.dir().map(Path::to_path_buf)) else {
            return (!narrow).then(|| "Essays  ›".into_any_element());
        };
        let whole = format!("Essays › {}", folders.join(" › "));
        let tip = whole.clone();
        let folder = shell::pressable(div().id("essay-folder"), Role::Button, format!("In {whole}"))
            .flex_none()
            .flex()
            .on_click(move |_, _, cx| {
                if let Some(ws) = Workspace::global(cx) {
                    ws.update(cx, |ws, cx| ws.show_folder(&dir, cx));
                }
            })
            .child(div().max_w(px(if narrow { 90. } else { 220. })).truncate().child(name))
            .child("  ›")
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
        Some(folder.into_any_element())
    }

    /// Asks for the folder the essay is to go to.
    pub fn move_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.with_file(window, cx, |_, doc, window, cx| cb_ui_kit::move_to::open(doc.path, window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_that_are_shown_are_named() {
        let (root, dir) = (Path::new("essays"), Path::new("essays/Book/Part 1"));
        assert_eq!(names(root, dir), ["Book", "Part 1"]);
        assert!(names(root, root).is_empty() && names(root, Path::new("elsewhere/Book")).is_empty());
        assert!(names(root, Path::new("essays/.trash/Book")).is_empty());
    }
}
