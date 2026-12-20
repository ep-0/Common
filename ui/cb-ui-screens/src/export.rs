//! An essay to Word, to PDF and to the printer. What is written is the text on screen, saved or not.

use cb_types::{DocId, DocMeta, ExportFormat, NoticeLevel, file_stem_for};
use cb_ui_kit::Workspace;
use gpui_kit::{Context, Window};

use crate::{EssayScreen, set_status, with_workspace};

impl EssayScreen {
    pub fn export_to_word(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.export(ExportFormat::Docx, window, cx);
    }

    pub fn export_to_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.export(ExportFormat::Pdf, window, cx);
    }

    /// Asks where to, beside the essay and under its title, and writes the file there.
    fn export(&mut self, fmt: ExportFormat, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).save_markdown().trim().is_empty() {
            return set_status(window, cx, "There is nothing to export yet");
        }
        self.with_file(window, cx, move |s, doc, window, cx| s.export_file(doc, fmt, window, cx));
    }

    fn export_file(&mut self, doc: DocMeta, fmt: ExportFormat, window: &mut Window, cx: &mut Context<Self>) {
        let dir = doc.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
        let name = format!("{}.{}", file_stem_for(&self.title()), fmt.extension());
        let asked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let dest = match asked.await {
                Ok(Ok(Some(dest))) => dest,
                Ok(Err(e)) => {
                    cx.update(|window, cx| fail(format!("Windows couldn't ask where to save: {e}"), window, cx)).ok();
                    return;
                }
                _ => return,
            };
            let Ok(written) = this.update_in(cx, |s, window, cx| {
                set_status(window, cx, "Exporting…");
                let text = s.editor.read(cx).save_markdown();
                cb_ui_kit::core(cx).export_doc(doc.id, text, fmt, dest)
            }) else {
                return;
            };
            let written = written.await;
            cx.update(|window, cx| match written {
                Ok(at) => {
                    let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    set_status(window, cx, format!("Exported as {name}"));
                }
                Err(e) => {
                    set_status(window, cx, "");
                    fail(format!("{}. {}", e.title, e.detail), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Opens a page for printing in the browser, whose print dialog comes up by itself.
    pub fn print(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).save_markdown().trim().is_empty() {
            return set_status(window, cx, "There is nothing to print yet");
        }
        self.with_file(window, cx, |s, doc, window, cx| s.print_file(doc.id, window, cx));
    }

    fn print_file(&mut self, doc: DocId, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.editor.read(cx).save_markdown();
        let page = cb_ui_kit::core(cx).print_doc(doc, text);
        set_status(window, cx, "Opening the print dialog in your browser…");
        cx.spawn_in(window, async move |_, cx| {
            let page = page.await;
            cx.update(|window, cx| match page {
                Ok(page) => cx.open_with_system(&page),
                Err(e) => {
                    set_status(window, cx, "");
                    fail(format!("{}. {}", e.title, e.detail), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// Says in the status bar what went wrong.
fn fail(text: String, window: &mut Window, cx: &mut gpui_kit::App) {
    with_workspace(window, cx, move |ws: &mut Workspace, _, cx| ws.tell(text, NoticeLevel::Error, cx));
}
