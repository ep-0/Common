//! When an essay is written to its file. A new essay has none until there is a word in it; its name comes from its first
//! line until a person names it; and an empty one leaves nothing behind.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use cb_types::title::{is_untitled, title_from_line};
use cb_types::{DocMeta, InsertPayload, SaveReason, SavedDoc};
use cb_ui_kit::Place;
use cb_ui_richtext::RichTextView;
use gpui_kit::{App, Context, Window};

use super::{EssayScreen, LastEssay, words_label};
use crate::video::auto_pause::parse_timestamp;
use crate::{set_page_status, set_status};

/// The pause in typing after which the essay is saved.
const PAUSE: Duration = Duration::from_millis(1500);

/// The longest that words wait for a pause that does not come.
const LONGEST_WAIT: Duration = Duration::from_secs(10);

/// How often the text is put where it outlasts a crash, while someone types.
const OFTEN: Duration = Duration::from_secs(2);

/// A text without the times in front of it, as "[14:22] ". Ctrl+Alt+T puts them into notes on a lecture, and they are no
/// name for an essay.
fn after_times(text: &str) -> &str {
    let mut rest = text.trim_start();
    while let Some((time, words)) = rest.strip_prefix('[').and_then(|r| r.split_once(']'))
        && parse_timestamp(time).is_some()
    {
        rest = words.trim_start();
    }
    rest
}

/// The title the first line gives: none while the caret is still in that line, unless the essay is being closed. A line
/// that holds only a time is passed over.
fn title_in(v: &RichTextView, closing: bool) -> Option<String> {
    let editor = &v.editor;
    let text = |b: &cb_richtext::Block| after_times(&b.inline.text.replace(cb_richtext::inline::ATOM_CHAR, "")).to_owned();
    let first = editor.doc.blocks.iter().find(|b| b.kind.is_textual() && !b.kind.is_note() && !text(b).trim().is_empty())?;
    if !closing && editor.selection().head.block == first.id {
        return None;
    }
    title_from_line(text(first).trim_start().lines().next()?)
}

/// The notes as one Markdown text with all their footnotes at its end. Two from one work come with the same label, so the
/// later ones get a number, as the editor gives them.
fn one_after_the_other(notes: &[InsertPayload]) -> String {
    let mut times: HashMap<&str, usize> = HashMap::new();
    let (mut texts, mut sources) = (Vec::new(), Vec::new());
    for n in notes {
        let (mut text, mut source) = (n.text.trim_end().to_owned(), n.footnote_definition.clone());
        if let (Some(key), Some(source)) = (&n.cite_key, &mut source) {
            let nth = times.entry(key).and_modify(|n| *n += 1).or_insert(1);
            let (mark, numbered) = (format!("[^{key}]"), format!("[^{key}.{nth}]"));
            if *nth > 1
                && let (Some(words), Some(rest)) = (text.strip_suffix(&mark), source.strip_prefix(&mark))
            {
                (text, *source) = (format!("{words}{numbered}"), format!("{numbered}{rest}"));
            }
        }
        texts.push(text);
        sources.extend(source);
    }
    texts.append(&mut sources);
    texts.join("\n\n")
}

impl EssayScreen {
    pub(super) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edits += 1;
        self.going_out = None;
        self.look_for_put_back(cx);
        self.stands.update(cx, |s, cx| s.follow(cx));
        let me = cx.entity().downgrade();
        cx.set_global(LastEssay(me));
        let waiting = self.unsaved_since.get_or_insert_with(Instant::now).elapsed();
        let first_word = self.doc.is_none() && !self.begun;
        if first_word || waiting >= LONGEST_WAIT {
            self.save(SaveReason::Autosave, window, cx);
        } else {
            self.autosave = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                this.update_in(cx, |s, window, cx| s.save(SaveReason::Autosave, window, cx)).ok();
            }));
        }
        self.keep_for_a_crash(cx);
        if self.wants_suggestions() {
            self.suggest = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(1200)).await;
                this.update_in(cx, |s, _, cx| s.refresh_suggestions(cx)).ok();
            }));
        }
        self.refresh_panel(cx);
        self.update_word_status(window, cx);
        cx.notify();
    }

    /// Tells the core what is not saved yet. It writes that to the recovery journal if the app has to stop at once. Not
    /// while that still has a text from the last time, which would go.
    fn keep_for_a_crash(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.as_ref().filter(|_| self.asking.unsaved.is_none()) else { return };
        if self.told_at.is_some_and(|at| at.elapsed() < OFTEN) {
            return;
        }
        self.told_at = Some(Instant::now());
        let text = self.editor.read(cx).save_markdown();
        cb_ui_kit::core(cx).recovery().update(doc.id, doc.path.clone(), text.into(), self.edits);
    }

    /// The file has the text of these changes, or the journal itself.
    fn kept(&self, edits: u64, cx: &App) {
        if let Some(doc) = &self.doc {
            cb_ui_kit::core(cx).recovery().saved(doc.id, edits);
        }
    }

    /// Where someone is in the essay.
    pub(crate) fn place(&self, cx: &App) -> Place {
        let (caret, scrolled) = self.editor.read(cx).place();
        Place { draft: self.draft, caret, scrolled }
    }

    /// Grows with everything that gets into the file, where it is a version or may become one.
    pub(crate) fn saved_so_far(&self) -> u64 {
        self.saved
    }

    /// Whether every change is in the file.
    pub fn is_saved(&self) -> bool {
        self.saved == self.edits
    }

    /// Whether there is nothing to save yet: a new essay without a word, whose file was never asked for.
    fn is_untouched(&self, cx: &App) -> bool {
        self.doc.is_none() && !self.begun && self.editor.read(cx).save_markdown().trim().is_empty()
    }

    pub fn save(&mut self, reason: SaveReason, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only.is_some() || self.is_untouched(cx) {
            return;
        }
        self.write(reason, window, cx, |_, _, _, _| {});
    }

    /// Writes the text, making the file if there is none, and then does `f`.
    pub(super) fn write(
        &mut self,
        reason: SaveReason,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, DocMeta, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let text = self.editor.read(cx).save_markdown();
        let core = cb_ui_kit::core(cx);
        let pending = match (&self.doc, self.draft) {
            (Some(doc), _) => core.save_doc(doc.id, text, reason),
            (None, Some(draft)) => {
                self.begun = true;
                core.save_new_doc(draft, text, reason)
            }
            // It is still being read, or could not be.
            (None, None) => return,
        };
        let (me, edits, words) = (cx.entity_id(), self.edits, self.editor.read(cx).word_count());
        self.unsaved_since = None;
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| match r {
                Ok(saved) => {
                    set_page_status(window, cx, me, words_label(words, s.target));
                    s.now_saved(edits, saved, window, cx);
                    if let Some(doc) = s.doc.clone() {
                        f(s, doc, window, cx);
                    }
                }
                Err(e) if e.is_changed_elsewhere() => {
                    s.kept(edits, cx);
                    if edits >= s.asking.settled {
                        s.asking.elsewhere = true;
                        set_status(window, cx, "Not saved yet: choose which text to keep.");
                        cx.notify();
                    }
                }
                Err(e) => {
                    set_status(window, cx, format!("Not saved: {}", e.title));
                    s.error = Some(e.to_string());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn now_saved(&mut self, edits: u64, saved: SavedDoc, window: &mut Window, cx: &mut Context<Self>) {
        // Not what was typed while it was being written.
        self.saved = self.saved.max(edits);
        self.error = None;
        self.asking.elsewhere = false;
        match &mut self.doc {
            // Its name and place are told by `moved`, which may already know a newer one.
            Some(doc) => {
                doc.word_count = saved.meta.word_count;
                doc.updated_at = saved.meta.updated_at;
            }
            None => self.set_doc(saved.meta, window, cx),
        }
        self.kept(edits, cx);
        self.stands.update(cx, |s, cx| s.store_words(cx));
        self.name_after_text(cx);
        cx.notify();
    }

    /// Does `f` with the essay's file, which is made now if there is none.
    pub(crate) fn with_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, DocMeta, &mut Window, &mut Context<Self>) + 'static,
    ) {
        match self.doc.clone() {
            Some(doc) => f(self, doc, window, cx),
            None => self.write(SaveReason::Autosave, window, cx, f),
        }
    }

    /// Puts notes into a new essay, one after the other with their sources under the text, and the caret before them. The
    /// first of them does not give the essay its name; `title` does.
    pub(crate) fn begin_with(
        &mut self,
        notes: Vec<InsertPayload>,
        title: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = one_after_the_other(&notes);
        self.editor.update(cx, |v, cx| {
            v.insert_at_caret(&text, window, cx);
            v.go_to_place(0, 0., window, cx);
        });
        self.not_a_title = title_in(self.editor.read(cx), true);
        self.with_file(window, cx, move |_, doc, window, cx| {
            if let Some(title) = title {
                let path = doc.path.clone();
                crate::with_workspace(window, cx, move |ws, _, cx| ws.rename_essay(path, title, cx));
            }
            let core = cb_ui_kit::core(cx);
            let recording = cx.spawn(async move |_, _| {
                for note in notes {
                    core.record_insertion(doc.id, note).await.ok();
                }
            });
            recording.detach();
        });
    }

    /// Offers the first line as the title. The core takes it as long as nobody named the essay.
    fn name_after_text(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.doc else { return };
        let Some(title) = title_in(self.editor.read(cx), false) else { return };
        if self.not_a_title.as_ref() == Some(&title) {
            return;
        }
        if doc.title == title || self.offered.as_ref() == Some(&title) {
            return;
        }
        self.offered = Some(title.clone());
        let named = cb_ui_kit::core(cx).name_after_text(doc.id, title);
        // It keeps the name it has if this fails, and its words are saved.
        cx.spawn(async move |_, _| named.await.ok()).detach();
    }

    /// Writes what is not in the file yet, names the essay and puts an empty one away: the tab or the window is closing.
    /// `None` when there is nothing to do.
    pub(crate) fn close(&self, cx: &App) -> Option<cb_api::Pending<()>> {
        if self.read_only.is_some() || self.is_untouched(cx) {
            return None;
        }
        // The file may be on its way: the core knows it by the same draft.
        let id = self.doc.as_ref().map(|d| d.id).or(self.draft)?;
        self.kept(self.edits, cx);
        let text = self.editor.read(cx).save_markdown();
        let blank = text.trim().is_empty();
        let unsaved = (self.saved != self.edits).then_some(text);
        let title = title_in(self.editor.read(cx), true).filter(|t| self.not_a_title.as_ref() != Some(t));
        // An essay that was only read keeps the name it has.
        let title = title.filter(|t| {
            self.doc.as_ref().is_none_or(|d| d.title != *t && (self.edits > 0 || is_untitled(&d.title)))
        });
        // One that was changed is told too, so that a version of it is kept, and so are notes on a lesson: the core knows
        // whether there is more in them than they were begun with.
        (unsaved.is_some() || blank || title.is_some() || self.edits > 0 || self.sheet).then(|| cb_ui_kit::core(cx).close_doc(id, unsaved, title))
    }

    /// Closes the tab of an essay that is nothing yet.
    pub(super) fn drop_untouched(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.draft.is_none() || !self.is_untouched(cx) {
            return false;
        }
        let me = cx.entity_id();
        crate::with_workspace(window, cx, move |ws, window, cx| {
            if let Some(ix) = ws.tabs.iter().position(|t| t.view.view.entity_id() == me) {
                ws.close_tab(ix, window, cx);
            }
        });
        true
    }
}
