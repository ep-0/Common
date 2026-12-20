//! What a dialogue can begin with: recent notes of the writer, offered under the first words of a way to discuss when
//! nothing has been said yet.

use cb_types::{EntryKind, EntryQuery, EntrySummary};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Role, StatefulInteractiveElement as _,
    Styled as _, div,
};

use super::DialogueScreen;

/// So many notes are offered.
const OFFERED: usize = 3;
/// So many are looked at to find them.
const LOOKED_AT: u32 = 30;
/// A note of fewer words says too little to talk about, and one of more is a text and no opening remark.
const WORDS: std::ops::RangeInclusive<usize> = 3..=120;

/// The writer's own recent thoughts and questions. Private ones are never offered.
pub(super) fn recent_notes() -> EntryQuery {
    EntryQuery {
        kinds: vec![EntryKind::Thought, EntryKind::Question],
        private: Some(false),
        limit: LOOKED_AT,
        ..EntryQuery::default()
    }
}

/// The text of the notes worth offering, newest first.
pub(super) fn worth_offering(notes: Vec<EntrySummary>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in notes {
        let text = n.display_text.trim().to_string();
        let fits = WORDS.contains(&text.split_whitespace().count());
        if fits && !n.private && !out.contains(&text) {
            out.push(text);
        }
        if out.len() == OFFERED {
            break;
        }
    }
    out
}

/// The notes as quiet lines; a click says one.
pub(super) fn render(notes: &[String], cx: &mut Context<DialogueScreen>) -> impl IntoElement + use<> {
    let rows = notes.iter().enumerate().map(|(ix, text)| {
        let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let said = text.clone();
        shell::pressable(div().id(("begin-with", ix)), Role::Button, line.clone())
            .px(px(10.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(c(colors::BORDER))
            .text_size(px(13.))
            .text_color(c(colors::TEXT_NAV))
            .hover(|s| s.bg(c(colors::HOVER)).text_color(c(colors::TEXT)))
            .child(div().w_full().truncate().child(line))
            .on_click(cx.listener(move |s, _, window, cx| s.say(said.clone(), window, cx)))
    });
    let rows: Vec<_> = rows.collect();
    div().flex().flex_col().gap(px(6.)).child(shell::muted("Or begin with a recent note")).children(rows)
}
