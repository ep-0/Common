//! Passages put aside with the essay, under its outline. Taking one out of the text stores it first; putting it back marks
//! it as deleted only when the text it is in is in the file.

use cb_types::{Cutting, CuttingId, DocId, SaveReason};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::{
    AnyElement, ClickEvent, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div,
};

use super::EssayScreen;
use crate::{say, set_status};

pub struct Cuttings {
    essay: WeakEntity<EssayScreen>,
    doc: Option<DocId>,
    pub list: Vec<Cutting>,
    /// The one deleted last, which keeps its place with "Undo" in it.
    pub deleted: Option<CuttingId>,
    loaded: bool,
}

impl Cuttings {
    pub(super) fn new(essay: WeakEntity<EssayScreen>, _cx: &mut Context<Self>) -> Self {
        Cuttings { essay, doc: None, list: Vec::new(), deleted: None, loaded: false }
    }

    /// The essay has a file now.
    pub(super) fn belong_to(&mut self, doc: DocId, cx: &mut Context<Self>) {
        if self.doc.replace(doc) != Some(doc) {
            self.loaded = false;
            self.refresh(cx);
        }
    }

    /// Its part of the side panel was opened, or the text changed while it is open.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = self.doc.filter(|_| !self.loaded) else { return };
        self.loaded = true;
        let list = cb_ui_kit::core(cx).cuttings(doc);
        cx.spawn(async move |this, cx| {
            let list = list.await;
            this.update(cx, |s, cx| {
                match list {
                    // One put aside meanwhile is in it, or in front of it.
                    Ok(list) => {
                        let newer = s.list.iter().filter(|c| list.iter().all(|l| l.id != c.id)).cloned();
                        s.list = newer.chain(list.iter().cloned()).collect();
                    }
                    Err(_) => s.loaded = false,
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, cutting: Cutting, cx: &mut Context<Self>) {
        self.list.retain(|c| c.id != cutting.id);
        let newer = self.list.iter().take_while(|c| c.created_at > cutting.created_at).count();
        self.list.insert(newer, cutting);
        cx.notify();
    }

    pub fn delete(&mut self, id: CuttingId, window: &mut Window, cx: &mut Context<Self>) {
        let gone = cb_ui_kit::core(cx).delete_cutting(id);
        self.mark(gone, Some(id), window, cx);
    }

    pub fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.deleted else { return };
        let back = cb_ui_kit::core(cx).restore_cutting(id);
        self.mark(back, None, window, cx);
    }

    fn mark(
        &mut self,
        marked: cb_api::Pending<()>,
        deleted: Option<CuttingId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let marked = marked.await;
            this.update_in(cx, |s, window, cx| match marked {
                Ok(()) => {
                    // Another one deleted before it is gone for good now.
                    let before = std::mem::replace(&mut s.deleted, deleted).filter(|_| deleted.is_some());
                    s.list.retain(|c| Some(c.id) != before || Some(c.id) == deleted);
                    cx.notify();
                }
                Err(e) => set_status(window, cx, format!("{}: {}", e.title, e.detail)),
            })
            .ok();
        })
        .detach();
    }
}

/// The words of a passage, without its formatting, a line for each paragraph.
fn plain(markdown: &str) -> String {
    let blocks = cb_richtext::markdown::parse_fragment(&cb_text::premises::numbered(markdown, ""));
    // Where a video was when a paragraph was begun is none of its words.
    let is_time = |style: &cb_richtext::Style| {
        style.link.as_ref().is_some_and(|l| cb_text::md::is_video_time(&l.title, &l.url))
    };
    let words = |inline: &cb_richtext::Inline| {
        let text: String = inline.spans().filter(|(_, style)| !is_time(style)).map(|(r, _)| &inline.text[r]).collect();
        text.replace(cb_richtext::inline::ATOM_CHAR, "").split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
    };
    let all = blocks.iter().filter(|(kind, ..)| !kind.is_note()).map(|(.., inline)| words(inline).trim().to_owned());
    all.filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n")
}

/// The first lines of a passage, as many words as fit in about three of them.
fn beginning(words: &str) -> String {
    const ABOUT: usize = 130;
    if words.chars().count() <= ABOUT {
        return words.to_owned();
    }
    let cut: String = words.chars().take(ABOUT).collect();
    let whole = cut.rsplit_once([' ', '\n']).map_or(cut.as_str(), |(whole, _)| whole);
    format!("{}…", whole.trim_end_matches([',', ';', ':', '.', ' ']))
}

impl Render for Cuttings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.list.is_empty() {
            return div();
        }
        let link = |id: (&'static str, usize), label: &'static str, name: String| {
            shell::pressable(div().id(id), Role::Button, name)
                .text_size(px(11.5))
                .text_color(c(colors::ACCENT))
                .hover(|s| s.underline())
                .child(label)
        };
        let rows = self.list.iter().enumerate().map(|(ix, cutting)| -> AnyElement {
            let words = plain(&cutting.text);
            let short: String = words.chars().take(60).map(|ch| if ch == '\n' { ' ' } else { ch }).collect();
            let (id, deleted) = (cutting.id, self.deleted == Some(cutting.id));
            let row = div().flex().flex_col().gap(px(4.));
            if deleted {
                // In the place of "Delete", so that the keyboard is on it.
                let undo = link(("remove-cutting", ix), "Undo", format!("Undo deleting: {short}"))
                    .on_click(cx.listener(|s, _: &ClickEvent, window, cx| s.undo_delete(window, cx)));
                return row
                    .child(div().flex().flex_row().items_center().gap(px(10.)).child(shell::muted("Deleted")).child(undo))
                    .into_any_element();
            }
            let text: SharedString = beginning(if words.is_empty() { &cutting.text } else { &words }).into();
            let (essay, passage) = (self.essay.clone(), cutting.clone());
            let put_back = link(("put-back", ix), "Put back", format!("Put back: {short}"))
                .tooltip(|window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("Put it in the text where the cursor is").build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    let passage = passage.clone();
                    essay.update(cx, |e, cx| e.put_back(passage, window, cx)).ok();
                });
            let delete = link(("remove-cutting", ix), "Delete", format!("Delete: {short}"))
                .on_click(cx.listener(move |s, _: &ClickEvent, window, cx| s.delete(id, window, cx)));
            row.child(
                div().text_size(px(13.)).line_height(px(19.)).text_color(c(colors::TEXT_BODY)).child(text),
            )
            .child(div().flex().flex_row().gap(px(10.)).child(put_back).child(delete))
            .into_any_element()
        });
        div().flex().flex_col().gap(px(12.)).child(shell::section_title("Put aside")).children(rows)
    }
}

/// `passage` with the spaces that some words of it need between the characters they go in.
fn spaced(passage: &str, before: Option<char>, after: Option<char>) -> String {
    let words = passage.trim_end_matches('\n');
    if words.contains('\n') {
        // Whole paragraphs stand by themselves.
        return passage.to_owned();
    }
    let opens = |ch: char| ch.is_whitespace() || matches!(ch, '(' | '[' | '"' | '\'' | '\u{201c}' | '\u{2018}' | '\u{2014}');
    let lead = before.is_some_and(|ch| !opens(ch)) && !words.starts_with("&#32;");
    let trail = after.is_some_and(char::is_alphanumeric) && !words.ends_with("&#32;");
    format!("{}{words}{}", if lead { " " } else { "" }, if trail { " " } else { "" })
}

/// A passage that went back into the text, as long as Ctrl+Z may take it out again.
pub(super) struct PutBack {
    cutting: Cutting,
    /// The text without it.
    before: String,
}

impl EssayScreen {
    /// Takes the selection out of the text and keeps it with the essay, with its formatting.
    pub fn put_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ed = &self.editor.read(cx).editor;
        let text = ed.selection_markdown();
        if self.read_only.is_some() || self.editor.read(cx).read_only {
            return set_status(window, cx, "This essay can only be read.");
        }
        // While a word is followed through the essay, what is selected is that word.
        if text.trim().is_empty() || self.editor.read(cx).followed().is_some() {
            return set_status(window, cx, "Select a passage to put it aside.");
        }
        if std::mem::replace(&mut self.putting_aside, true) {
            return;
        }
        let (from, to) = ed.ordered();
        let (from, to) = (ed.anchor_at(from), ed.anchor_at(to));
        if self.doc.is_none() {
            // Its file is being made, and this is done when it is there. If that fails, it can be asked again.
            self.putting_aside = false;
        }
        self.with_file(window, cx, move |s, doc, window, cx| {
            s.putting_aside = true;
            let kept = cb_ui_kit::core(cx).put_aside(doc.id, text);
            cx.spawn_in(window, async move |this, cx| {
                let kept = kept.await;
                this.update_in(cx, |s, window, cx| {
                    s.putting_aside = false;
                    match kept {
                        Ok(cutting) => s.take_out(cutting, from, to, window, cx),
                        Err(e) => set_status(window, cx, format!("{}: {}", e.title, e.detail)),
                    }
                })
                .ok();
            })
            .detach();
        });
    }

    /// The passage is stored, so it can leave the text, if it is still what was selected.
    fn take_out(
        &mut self,
        cutting: Cutting,
        from: cb_richtext::edit::Anchor,
        to: cb_richtext::edit::Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = cutting.text.clone();
        self.cuttings.update(cx, |p, cx| p.add(cutting, cx));
        let gone = self.editor.update(cx, |v, cx| {
            let was = v.editor.selection();
            let (anchor, head) = (v.editor.resolve_anchor(from), v.editor.resolve_anchor(to));
            // Someone who went on elsewhere meanwhile stays there.
            let there = ((was.anchor, was.head) != (anchor, head) && (was.head, was.anchor) != (anchor, head))
                .then(|| (v.editor.anchor_at(was.anchor), v.editor.anchor_at(was.head)));
            v.editor.set_selection(cb_richtext::edit::Selection { anchor, head });
            if v.editor.selection_markdown() != text {
                v.editor.set_selection(was);
                return false;
            }
            v.delete_selection(window, cx);
            if let Some((anchor, head)) = there {
                let (anchor, head) = (v.editor.resolve_anchor(anchor), v.editor.resolve_anchor(head));
                v.editor.set_selection(cb_richtext::edit::Selection { anchor, head });
                cx.notify();
            }
            true
        });
        let said = if gone {
            "Put aside. It is under Outline in the side panel."
        } else {
            "A copy is put aside. The passage was changed meanwhile, so it is still in the text."
        };
        say(window, cx, said);
    }

    /// Puts a passage back where the caret is, as one undo step.
    pub fn put_back(&mut self, cutting: Cutting, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_only.is_some() || self.editor.read(cx).read_only {
            return set_status(window, cx, "This essay can only be read.");
        }
        let there = self.cuttings.update(cx, |p, cx| {
            let before = p.list.len();
            p.list.retain(|c| c.id != cutting.id);
            cx.notify();
            p.list.len() < before
        });
        if !there {
            return;
        }
        self.uncover_text(cx);
        let before = self.editor.read(cx).save_markdown();
        self.editor.update(cx, |v, cx| {
            v.editor.history.barrier();
            let head = v.editor.selection().head;
            let (left, right) = v.editor.doc.block(head.block).map_or(("", ""), |b| b.inline.text.split_at(head.offset));
            let passage = spaced(&cutting.text, left.chars().next_back(), right.chars().next());
            v.insert_at_caret(&passage, window, cx);
            v.editor.history.barrier();
        });
        let id = cutting.id;
        self.put_back.push(PutBack { cutting, before });
        // It is told that it changed a moment later, so this is counted here.
        self.edits += 1;
        self.write(SaveReason::Autosave, window, cx, move |s, _, _, cx| {
            if s.put_back.iter().any(|p| p.cutting.id == id) {
                let gone = cb_ui_kit::core(cx).delete_cutting(id);
                // It stays listed if this fails: better twice than not at all.
                cx.spawn(async move |_, _| gone.await.ok()).detach();
            }
        });
        let text = gpui_kit::Focusable::focus_handle(self.editor.read(cx), cx);
        window.focus(&text, cx);
    }

    /// A passage that Ctrl+Z took out of the text again is put aside again. Looked at with every change: after the next
    /// word the text is no longer what it was.
    pub(super) fn look_for_put_back(&mut self, cx: &mut Context<Self>) {
        if self.put_back.is_empty() || !self.editor.read(cx).editor.history.can_redo() {
            return;
        }
        let text = self.editor.read(cx).save_markdown();
        for out in self.put_back.extract_if(.., |p| p.before == text).collect::<Vec<_>>() {
            let back = cb_ui_kit::core(cx).restore_cutting(out.cutting.id);
            cx.spawn(async move |_, _| back.await.ok()).detach();
            self.cuttings.update(cx, |p, cx| p.add(out.cutting, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{plain, spaced};

    #[test]
    fn a_passage_is_listed_without_the_times_of_a_video() {
        let time = "[0:20](https://youtu.be/aqz-KE-bpKQ?t=20 \"At 0:20 in Big Buck Bunny\")";
        assert_eq!(plain(&format!("{time} three *four*\n\n- {time} five\n")), "three four\nfive");
        assert_eq!(plain(&format!("(@p-abcde) {time} six\n")), "(1) six");
        assert_eq!(plain("See [0:20](https://example.org) there.\n"), "See 0:20 there.");
    }

    #[test]
    fn words_go_back_with_a_space_around_them_where_there_is_none() {
        assert_eq!(spaced("*some* words", Some('.'), None), " *some* words");
        assert_eq!(spaced("some words\n", Some(' '), Some('t')), "some words ");
        assert_eq!(spaced("some words&#32;", Some(' '), Some('t')), "some words&#32;");
        assert_eq!(spaced("some words", Some('('), Some(',')), "some words");
        assert_eq!(spaced("One.\n\nTwo.", Some('.'), Some('t')), "One.\n\nTwo.");
    }
}
