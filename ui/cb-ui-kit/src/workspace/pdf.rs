//! Opening a book, a PDF or an EPUB file, to read it beside an essay.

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

    /// Files dropped on the window from Explorer: each book opens as if it was chosen with "Open a PDF". Other files
    /// are not opened; one quiet line says so.
    pub fn dropped(&mut self, files: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let mut others = 0;
        for file in files {
            match Dropped::of(file) {
                Dropped::Book => self.read_pdf(file.clone(), window, cx),
                Dropped::Other => others += 1,
            }
        }
        if others > 0 {
            let said = if others == files.len() { "Only books (PDF and EPUB files) can be opened here" } else { "Only the books were opened" };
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
    Other,
}

impl Dropped {
    pub fn of(file: &std::path::Path) -> Dropped {
        let ending = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ending.as_str() {
            "pdf" | "epub" => Dropped::Book,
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
        assert_eq!(of("C:\\Books\\notes.txt"), Dropped::Other);
        assert_eq!(of("C:\\Books\\no ending"), Dropped::Other);
    }
}
