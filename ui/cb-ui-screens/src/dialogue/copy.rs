//! Copying from a dialogue: what is selected with the mouse, one message, or all of it.

use cb_types::{Beside, BesideKind, DialogueView, DocId, Seed, Timestamp, Turn, TurnRole};
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::base::TextSelection;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};

use super::{DialogueScreen, shown};
use crate::plain::plain;
use crate::set_status;

/// A longer reply is drawn in several parts. One that is parsed in the background has no height when it is first drawn,
/// and the transcript would not go to the right place.
const PART: usize = 4 * 1024;

/// A message or note, as it was written.
pub(super) fn as_written(t: &Turn) -> impl IntoElement + use<> {
    div().children(plain(&format!("words-{}", t.id), &t.content))
}

/// A reply, with the formatting the AI gave it.
pub(super) fn formatted(t: &Turn) -> Vec<AnyElement> {
    let style = TextViewStyle::default().paragraph_gap(rems(1.)).heading_font_size(|_, _| px(18.));
    let parts = parts(&readable(&t.content), PART).into_iter().enumerate().map(|(ix, part)| {
        let id = SharedString::from(format!("reply-{}-{ix}", t.id));
        TextView::markdown(id, part).style(style.clone()).selectable(true).into_any_element()
    });
    parts.collect()
}

/// The reply as Markdown that shows what stands there: a line that ends is one that ends, and what looks like HTML or a
/// picture is only text (a picture would be fetched from the internet).
fn readable(reply: &str) -> String {
    let mut out = String::with_capacity(reply.len() + 64);
    let mut fenced = false;
    let mut lines = reply.lines().peekable();
    while let Some(line) = lines.next() {
        let bare = line.trim();
        let fence = bare.starts_with("```") || bare.starts_with("~~~");
        if fenced || fence {
            fenced ^= fence;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        // Under a line of text these would make a heading of it.
        let rule = !bare.is_empty() && (bare.chars().all(|c| c == '-') || bare.chars().all(|c| c == '='));
        if rule && !out.ends_with("\n\n") {
            out.push('\n');
        }
        let mut code = false;
        let mut chars = line.trim_end().chars().peekable();
        while let Some(ch) = chars.next() {
            code ^= ch == '`';
            match ch {
                '<' if !code => out.push_str("\\<"),
                '!' if !code && chars.peek() == Some(&'[') => out.push_str("\\!"),
                _ => out.push(ch),
            }
        }
        if !bare.is_empty() && lines.peek().is_some_and(|next| !next.trim().is_empty()) {
            out.push_str("  ");
        }
        out.push('\n');
    }
    out
}

/// `text` in parts of at most `most` bytes, cut where a paragraph ends. A paragraph that is longer stays whole.
fn parts(text: &str, most: usize) -> Vec<String> {
    if text.len() <= most {
        return vec![text.to_owned()];
    }
    let mut parts = vec![String::new()];
    let mut fenced = false;
    for paragraph in text.split_inclusive("\n\n") {
        let full = parts.last().is_some_and(|p| !p.is_empty() && p.len() + paragraph.len() > most);
        if full && !fenced {
            parts.push(String::new());
        }
        let fences = paragraph.lines().filter(|l| l.trim().starts_with("```") || l.trim().starts_with("~~~"));
        fenced ^= fences.count() % 2 == 1;
        if let Some(part) = parts.last_mut() {
            part.push_str(paragraph);
        }
    }
    parts
}

/// All of a dialogue, to paste elsewhere.
pub(super) fn as_text(v: &DialogueView) -> String {
    let seed = (!v.seed_text.trim().is_empty()).then(|| format!("About: {}", v.seed_text.trim()));
    let said = shown(v).filter(|t| !t.content.trim().is_empty()).map(|t| {
        let text = t.content.trim();
        match t.role {
            TurnRole::User => format!("You: {text}"),
            TurnRole::Assistant if super::lesson::is_the_lessons(&v.seed, t) => format!("Lesson: {text}"),
            TurnRole::Assistant => format!("AI: {text}"),
            TurnRole::Note => text.to_owned(),
        }
    });
    seed.into_iter().chain(said).collect::<Vec<_>>().join("\n\n")
}

fn copy(text: String, window: &mut Window, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    set_status(window, cx, "Copied");
}

/// The essay a dialogue is about.
fn essay_of(v: &DialogueView) -> Option<DocId> {
    match &v.seed {
        Seed::Selection { doc, .. } => Some(*doc),
        _ => None,
    }
}

/// Keeps words from a dialogue with the essay it is about, after the objections that are there.
fn keep_as_objection(doc: DocId, words: String, window: &mut Window, cx: &mut App) {
    let place = Timestamp::now().as_millisecond();
    let kept = cb_ui_kit::core(cx).keep_beside(Beside::new(doc, BesideKind::Objection, words, None, place));
    window
        .spawn(cx, async move |cx| {
            let said = match kept.await {
                Ok(()) => "Kept with the objections to the essay, under Argument.".to_owned(),
                Err(e) => format!("{}. {}", e.title, e.detail),
            };
            cx.update(|window, cx| crate::say(window, cx, said)).ok();
        })
        .detach();
}

impl DialogueScreen {
    /// Keeps these words as an objection, if the dialogue is about an essay.
    pub fn keep_objection(&self, words: String, window: &mut Window, cx: &mut App) {
        if let Some(doc) = self.view.as_ref().and_then(essay_of) {
            keep_as_objection(doc, words, window, cx);
        }
    }

    /// Puts the whole dialogue on the clipboard.
    pub fn copy_dialogue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = &self.view {
            copy(as_text(v), window, cx);
        }
    }

    /// `el`, which shows `t`, with what a right click on it offers.
    pub(super) fn with_menu(&self, el: AnyElement, t: &Turn, cx: &mut Context<Self>) -> AnyElement {
        let text = t.content.trim().to_owned();
        if text.is_empty() {
            return el;
        }
        let change = self.changeable().filter(|last| last.id == t.id).map(|_| cx.entity().downgrade());
        // Only what was selected: an answer as a whole is seldom one objection.
        let essay = self.view.as_ref().and_then(essay_of);
        let again = self.can_answer_again(t).then(|| self.answer_again_menu(cx));
        let turn = div().id(SharedString::from(format!("turn-{}", t.id))).child(el);
        // The keyboard can go to the last reply, for this menu. A click leaves it in the box.
        let turn = match again {
            Some(_) => turn
                .role(Role::Group)
                .aria_label("The last answer")
                .aria_keyshortcuts("Shift+F10")
                .tab_index(0)
                // The ring takes no room of its own: the menu closes when what it belongs to changes its size.
                .m(px(-1.))
                .border_1()
                .border_color(gpui_kit::transparent_black())
                .rounded(px(5.))
                .focus_visible(|s| s.border_color(c(colors::SELECTED_BAR)))
                .capture_any_mouse_down(|_, window, _| window.prevent_default()),
            None => turn,
        };
        turn.context_menu(move |menu, window, cx| {
                // A click in the menu ends the selection.
                let selected = TextSelection::selected_text(window, cx).trim().to_owned();
                let (text, to_keep) = (text.clone(), selected.clone());
                let change = change.clone().map(|me| {
                    PopupMenuItem::new("Change").on_click(move |_, window, cx| {
                        me.update(cx, |s, cx| s.change_last(window, cx)).ok();
                    })
                });
                let menu = menu.item(
                    PopupMenuItem::new("Copy")
                        .disabled(selected.is_empty())
                        .on_click(move |_, window, cx| copy(selected.clone(), window, cx)),
                )
                .item(PopupMenuItem::new("Copy message").on_click(move |_, window, cx| copy(text.clone(), window, cx)));
                let menu = match essay {
                    Some(doc) => menu.item(
                        PopupMenuItem::new("Keep as an objection to the essay")
                            .disabled(to_keep.is_empty())
                            .on_click(move |_, window, cx| keep_as_objection(doc, to_keep.clone(), window, cx)),
                    ),
                    None => menu,
                };
                let menu = change.into_iter().fold(menu, |menu, change| menu.item(change));
                match &again {
                    Some(again) => again(menu.separator(), window, cx),
                    None => menu,
                }
            })
            .into_any_element()
    }

    /// Text is being selected in the transcript. The keyboard stays in the box under it, and Ctrl+C copies what is
    /// selected here, not what was selected there.
    pub(super) fn selecting(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left || !TextSelection::is_selectable_at(ev.position, window, cx) {
            return;
        }
        window.prevent_default();
        self.composer.update(cx, |c, cx| {
            let at = c.cursor();
            c.set_selected_range(at..at, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_shows_what_stands_in_it() {
        assert_eq!(readable("Claim: a\nGrounds: b\n\nSo c."), "Claim: a  \nGrounds: b\n\nSo c.\n");
        assert_eq!(readable("![x](http://a/b.png) <img src=c>"), "\\![x](http://a/b.png) \\<img src=c>\n");
        assert_eq!(readable("`a<b`"), "`a<b`\n");
        assert_eq!(readable("```\na<b\nc\n```"), "```\na<b\nc\n```\n");
        assert_eq!(readable("One\n---\nTwo"), "One  \n\n---  \nTwo\n");
    }

    #[test]
    fn no_part_of_a_long_reply_is_lost() {
        let long = format!("{}```\n{}```\n\nEnd.", "Some words.\n\n".repeat(30), "code\n\n".repeat(40));
        let parts = parts(&long, 100);
        assert!(parts.len() > 3);
        assert_eq!(parts.concat(), long);
        assert!(parts.iter().all(|p| p.matches("```").count() % 2 == 0), "a block of code stays whole");
    }
}
