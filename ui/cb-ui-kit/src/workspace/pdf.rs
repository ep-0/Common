//! Opening a book (PDF or EPUB) or a video lecture to view it beside an essay.

use gpui_kit::PathPromptOptions;

use super::*;

impl Workspace {
    /// Asks for a book (a PDF or an EPUB file) and opens it.
    pub fn ask_for_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open a book".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = chosen.await else { return };
            let Some(file) = files.into_iter().next() else { return };
            this.update_in(cx, |ws, window, cx| ws.read_pdf(file, window, cx)).ok();
        })
        .detach();
    }

    /// Asks for a local video file and opens it beside the current essay (or in a new tab).
    pub fn ask_for_video(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open a video".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = chosen.await else { return };
            let Some(file) = files.into_iter().next() else { return };
            this.update_in(cx, |ws, window, cx| ws.open_video(file, window, cx)).ok();
        })
        .detach();
    }

    /// Opens a local video file beside an open essay (or as a tab if nothing is open).
    pub fn open_video(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_video_there(&path, cx) {
            self.open_to_read(Screen::Video { path }, window, cx);
        }
    }

    /// Whether there is such a file. If not, that is said.
    fn is_video_there(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let there = path.is_file();
        if !there {
            self.tell(format!("Could not find video file: {}", path.display()), NoticeLevel::Error, cx);
        }
        there
    }

    /// Plays a video from a place on. One in sight goes on where it is; any other is opened first, beside an open essay.
    pub fn watch_from(&mut self, screen: Screen, secs: u32, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.tabs.iter().find(|t| t.screen.same_tab(&screen)).map(|t| t.id());
        if let (Screen::Video { path }, None) = (&screen, open)
            && !self.is_video_there(path, cx)
        {
            return;
        }
        if !open.is_some_and(|id| self.in_sight(id)) {
            self.open_to_read(screen.clone(), window, cx);
        }
        cx.emit(WorkspaceEvent::VideoAt { screen, secs, play: true });
    }

    /// Files dropped on the window from Explorer: each book or video opens beside the essay. Other files are not
    /// opened; one quiet line says so.
    pub fn dropped(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let mut others = 0;
        for file in files {
            match Dropped::of(file) {
                Dropped::Book => self.read_pdf(file.clone(), window, cx),
                Dropped::Video => self.open_video(file.clone(), window, cx),
                Dropped::Other => others += 1,
            }
        }
        if others > 0 {
            let said = if others == files.len() {
                "Only books (PDF, EPUB) and videos can be opened here"
            } else {
                "Only the books and videos were opened"
            };
            self.set_status(said, cx);
        }
    }

    /// Opens the book in this file. What is wrong with the file is said on its page.
    pub fn read_pdf(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let opened = crate::core(cx).open_book(path);
        cx.spawn_in(window, async move |this, cx| {
            let opened = opened.await;
            this.update_in(cx, |ws, window, cx| match opened {
                Ok(book) => ws.open_to_read(Screen::Reading { id: book.id }, window, cx),
                Err(e) => ws.tell(format!("{}: {}", e.title, e.detail), NoticeLevel::Error, cx),
            })
            .ok();
        })
        .detach();
    }
}

/// What a dropped file is, told by its ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dropped {
    /// A PDF or an EPUB.
    Book,
    /// A local video file.
    Video,
    Other,
}

impl Dropped {
    pub fn of(file: &std::path::Path) -> Dropped {
        let ending = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ending.as_str() {
            "pdf" | "epub" => Dropped::Book,
            "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "ogv" => Dropped::Video,
            _ => Dropped::Other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dropped;

    #[test]
    fn a_dropped_file_is_told_by_its_ending() {
        let of = |name: &str| Dropped::of(std::path::Path::new(name));
        assert_eq!(of("C:\\Books\\Metaphysics.PDF"), Dropped::Book);
        assert_eq!(of("C:\\Books\\Republic.epub"), Dropped::Book);
        assert_eq!(of("C:\\Lectures\\hegel-01.mp4"), Dropped::Video);
        assert_eq!(of("C:\\Lectures\\Seminar.MKV"), Dropped::Video);
        assert_eq!(of("C:\\Lectures\\talk.webm"), Dropped::Video);
        assert_eq!(of("C:\\Books\\notes.txt"), Dropped::Other);
        assert_eq!(of("C:\\Books\\no ending"), Dropped::Other);
    }
}
