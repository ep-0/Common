//! An essay to Word, to PDF and to the printer. What is written is the text on screen, saved or not.

use cb_types::{DocId, DocMeta, ExportFormat, NoticeLevel, file_stem_for};
use cb_ui_kit::Workspace;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{AnyElement, Context, Window};

use crate::{EssayScreen, set_status, with_workspace};

/// Where an essay was to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GoingOut {
    File(ExportFormat),
    Printer,
}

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
        if self.asks_about_gaps(GoingOut::File(fmt), cx) {
            return;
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
        if self.asks_about_gaps(GoingOut::Printer, cx) {
            return;
        }
        self.with_file(window, cx, |s, doc, window, cx| s.print_file(doc.id, window, cx));
    }

    /// With gaps in the text it is asked first. Asked for a second time, the essay goes out as it is.
    fn asks_about_gaps(&mut self, to: GoingOut, cx: &mut Context<Self>) -> bool {
        let asks = self.going_out != Some(to) && self.editor.read(cx).has_gaps();
        self.going_out = asks.then_some(to);
        cx.notify();
        asks
    }

    fn go_to_gap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.going_out = None;
        self.editor.update(cx, |v, cx| v.next_gap(window, cx));
        cx.notify();
    }

    fn go_out_anyway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.going_out {
            Some(GoingOut::File(fmt)) => self.export(fmt, window, cx),
            Some(GoingOut::Printer) => self.print(window, cx),
            None => {}
        }
    }

    /// The line above the text that says so.
    pub(crate) fn gaps_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let to = self.going_out?;
        let anyway = if to == GoingOut::Printer { "Print anyway" } else { "Export anyway" };
        let button = |id: &'static str, label: &'static str| Button::new(id).label(label).small().outline();
        Some(crate::essay::asking_for(
            "There is still a gap in this essay.",
            None,
            button("go-to-gap", "Go to it").on_click(cx.listener(|s, _, window, cx| s.go_to_gap(window, cx))),
            button("gap-anyway", anyway).on_click(cx.listener(|s, _, window, cx| s.go_out_anyway(window, cx))),
        ))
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
