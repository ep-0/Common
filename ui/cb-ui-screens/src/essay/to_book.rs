//! From a quotation taken from a book back to its page: the right-click menu on the quotation, or on its footnote,
//! opens the book beside the essay there, with the passage in sight.

use cb_ui_kit::Screen;
use gpui_kit::{Context, Window};

use crate::reader::back::page_in_note;
use crate::{EssayScreen, ReaderScreen, set_status, with_workspace};

impl EssayScreen {
    /// Opens the book that the quotation or footnote at the caret cites, at the page the words were taken from. If its
    /// file is gone, the reader says so in its place.
    pub fn open_cited_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let near = self.editor.read(cx).editor.note_near_caret();
        let cited = near.and_then(|(label, quoted, note)| {
            let key = cb_text::cite::label_keys(&label).find(|k| cb_text::cite::is_book_key(k))?.to_owned();
            Some((key, quoted, note))
        });
        let Some((key, quoted, note)) = cited else {
            return set_status(window, cx, "Put the caret in a quotation from a book first");
        };
        let page = page_in_note(&note);
        let found = cb_ui_kit::core(cx).cited_book(key);
        cx.spawn_in(window, async move |_, cx| {
            let found = found.await;
            cx.update(|window, cx| {
                let Ok(Some(id)) = found else { return set_status(window, cx, "The book isn't known here") };
                with_workspace(window, cx, move |ws, window, cx| {
                    ws.open_to_read(Screen::Reading { id }, window, cx);
                    let reader = ws.tabs.iter().filter_map(|t| t.view.view.clone().downcast::<ReaderScreen>().ok());
                    let reader = reader.into_iter().find(|r| r.read(cx).id == id);
                    if let Some(reader) = reader {
                        reader.update(cx, |r, cx| r.show_quoted(quoted, page, cx));
                    }
                });
            })
            .ok();
        })
        .detach();
    }
}
