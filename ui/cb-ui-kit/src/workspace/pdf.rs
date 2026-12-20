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
