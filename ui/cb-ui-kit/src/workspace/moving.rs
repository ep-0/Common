//! Putting essays and folders into another folder, and undoing it.

use std::path::PathBuf;

use cb_api::CoreError;

use super::*;

/// An essay of the sidebar on its way to a folder, or to a side.
#[derive(Clone)]
pub(super) struct DraggedEssay {
    pub(super) doc: DocId,
    /// The folder it is in.
    pub(super) folder: Option<PathBuf>,
}

/// What was moved last, and the way back.
pub(super) struct Moved {
    pub(super) title: SharedString,
    /// As in: moved to “Time”.
    pub(super) says: SharedString,
    now: PathBuf,
    back_to: PathBuf,
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl Workspace {
    /// Moves `what`, an essay's file or a folder, into the folder `to`, says so in the status bar and offers to undo it.
    pub fn move_into(&mut self, what: PathBuf, to: PathBuf, _window: &mut Window, cx: &mut Context<Self>) {
        let (what, to) = (self.place_now(what), self.place_now(to));
        let Some(back_to) = what.parent().map(Path::to_path_buf).filter(|p| *p != to) else { return };
        let essay = self.essays.iter().find(|e| e.path == what).map(|e| e.title.clone());
        let title = essay.unwrap_or_else(|| name_of(&what).into());
        let says = if self.tree.root.as_ref() == Some(&to) {
            format!("moved out of “{}”", name_of(&back_to))
        } else {
            format!("moved to “{}”", name_of(&to))
        };
        let pending = crate::core(cx).move_path(what.clone(), to);
        cx.spawn(async move |this, cx| {
            let moved = pending.await;
            this.update(cx, |ws, cx| match moved {
                Ok(now) if now == what => {}
                Ok(now) => {
                    ws.moved = Some(Moved { title, says: says.into(), now, back_to });
                    ws.show_undo(cx);
                    ws.refresh_lists(cx);
                }
                Err(e) => ws.refused(&e, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The same for an essay of the sidebar; `None` takes it out of its folder.
    pub(super) fn drop_essay(&mut self, doc: DocId, to: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let essay = self.essays.iter().find(|e| e.id == doc).map(|e| e.path.clone());
        if let (Some(essay), Some(to)) = (essay, to.or_else(|| self.tree.root.clone())) {
            self.move_into(essay, to, window, cx);
        }
    }

    /// Puts what was moved last back into the folder it was in.
    pub fn undo_move(&mut self, cx: &mut Context<Self>) {
        let Some(m) = self.moved.take() else { return };
        self.undo_shown = false;
        cx.notify();
        let pending = crate::core(cx).move_path(m.now.clone(), m.back_to.clone());
        cx.spawn(async move |this, cx| {
            let back = pending.await;
            this.update(cx, |ws, cx| match back {
                Ok(_) => ws.refresh_lists(cx),
                Err(e) => {
                    ws.refused(&e, cx);
                    if ws.moved.is_none() {
                        ws.moved = Some(m);
                        ws.show_undo(cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Says why the core did not do something. The sentence for a name that is taken or not allowed needs no heading.
    pub(super) fn refused(&mut self, e: &CoreError, cx: &mut Context<Self>) {
        if e.is_name_taken() || e.title == "Choose another name" {
            self.tell(e.detail.clone(), NoticeLevel::Warning, cx);
        } else {
            self.tell(e.to_string(), NoticeLevel::Error, cx);
        }
    }

    /// Where the essay or the folder is that was at `path`: its name may have followed its first line since then.
    pub(super) fn place_now(&self, path: PathBuf) -> PathBuf {
        let mut at = path;
        // Two names can have been exchanged.
        for _ in 0..16 {
            let is_there = self.essays.iter().any(|e| e.path == at) || self.tree.folders.iter().any(|f| f.path == at);
            match self.went.get(&at) {
                Some(to) if !is_there => at.clone_from(to),
                _ => break,
            }
        }
        at
    }

    /// An essay was renamed, moved, deleted or brought back.
    pub(super) fn essay_moved(
        &mut self,
        doc: DocId,
        from: &Path,
        to: &Path,
        title: &str,
        trashed: bool,
        cx: &mut Context<Self>,
    ) {
        if trashed {
            self.in_trash.insert(doc, to.to_path_buf());
            self.close_what_went_later(doc, to, cx);
            return;
        }
        self.in_trash.remove(&doc);
        if let Some(e) = self.essays.iter_mut().find(|e| e.id == doc) {
            e.path = to.to_path_buf();
            e.title = title_or_untitled(title);
        }
        if from != to {
            self.went.insert(from.to_path_buf(), to.to_path_buf());
            if let Some(m) = self.moved.as_mut().filter(|m| m.now == from) {
                m.now = to.to_path_buf();
            }
        }
    }

    /// A folder was renamed, moved, deleted or brought back. The essays in it are told of one by one after this.
    pub(super) fn folder_moved(&mut self, from: &Path, to: &Path, trashed: bool) {
        let after = |path: &Path| {
            let rest = path.strip_prefix(from).ok()?;
            Some(if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) })
        };
        self.tree.follow(trashed, after);
        // What was deleted from it comes back into it. The folder itself comes back to where it was.
        for d in &mut self.deleted {
            let was = match d {
                Trashed::Essay(d) => &mut d.was,
                Trashed::Folder(d) => &mut d.was,
                Trashed::Dialogue(_) => continue,
            };
            if was.as_path() != from
                && let Some(now) = after(was)
            {
                *was = now;
            }
        }
        if trashed {
            return;
        }
        self.went.insert(from.to_path_buf(), to.to_path_buf());
        if let Some(m) = &mut self.moved {
            for path in [&mut m.now, &mut m.back_to] {
                if let Some(now) = after(path) {
                    *path = now;
                }
            }
        }
    }
}
