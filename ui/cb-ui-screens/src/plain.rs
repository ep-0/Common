//! Plain words that can be selected, together with what stands above and below them.
//!
//! The kit numbers its `TextView`s in the order they are drawn, and gives every `SelectableText` the number 0. With
//! both on a page, a selection from a heading to a question leaves out the text between them. So the plain words of a
//! page are `TextView`s too, of Markdown that shows what was written.

use gpui_kit::base::SelectableText;
use gpui_kit::component::text::TextView;
use gpui_kit::{AnyElement, IntoElement as _, SharedString};

/// The kit parses longer text in the background, and it has no height when it is first drawn.
const PART: usize = 4 * 1024;

/// `text` as it stands: its lines, and what they begin with. Of several spaces within a line one is shown.
pub(crate) fn plain(id: &str, text: &str) -> Vec<AnyElement> {
    let Some(parts) = parts(text) else {
        // A line that long cannot be cut without showing it.
        return vec![SelectableText::new(SharedString::from(id.to_owned()), text.to_owned()).into_any_element()];
    };
    let view = |(ix, part)| {
        TextView::markdown(SharedString::from(format!("{id}-{ix}")), part).selectable(true).into_any_element()
    };
    parts.into_iter().enumerate().map(view).collect()
}

/// The Markdown that shows `text`, cut between lines. `None` if one line is too long for a part.
fn parts(text: &str) -> Option<Vec<String>> {
    let mut parts = vec![String::new()];
    for line in text.trim_end().trim_start_matches('\n').lines() {
        let line = written(line);
        if line.len() > PART {
            return None;
        }
        let full = parts.last().is_some_and(|p| p.len() + line.len() + 2 > PART);
        if full {
            parts.push(String::new());
        }
        let part = parts.last_mut()?;
        if !part.is_empty() {
            // All of it is one paragraph, in which a line ends where it did. An empty line stays one.
            part.push_str("\\\n");
        }
        part.push_str(&line);
    }
    Some(parts)
}

/// One line with nothing in it that means something in Markdown.
fn written(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 16);
    let begins = line.len() - line.trim_start().len();
    let ends = line.trim_end().len();
    if line.trim().is_empty() {
        return out;
    }
    let body = &line[begins..ends];
    // "12." and "12)" begin a list.
    let number = body.bytes().take_while(u8::is_ascii_digit).count();
    for (at, ch) in line.char_indices() {
        let first = at == begins;
        match ch {
            // Others would not be shown.
            ' ' if at < begins => out.push('\u{a0}'),
            '\t' if at < begins => out.push_str("\u{a0}\u{a0}\u{a0}\u{a0}"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '$' | '&' | '^' | '{' | '}' | '@' => {
                out.push('\\');
                out.push(ch);
            }
            '#' | '+' | '-' | '=' if first => {
                out.push('\\');
                out.push(ch);
            }
            '.' | ')' if number > 0 && at == begins + number => {
                out.push('\\');
                out.push(ch);
            }
            // Addresses stay words: nobody wrote them as links.
            ':' if line[at..].starts_with("://") => out.push_str("\\:"),
            '.' if line[..at].to_ascii_lowercase().ends_with("www") => out.push_str("\\."),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext as _;
    use gpui_kit::component::text::TextViewState;

    use super::{PART, parts};

    /// What stands there: lines end where they did, and only spaces within a line and at its end may go.
    fn shown(text: &str) -> String {
        let line = |line: &str| {
            let begins = line.len() - line.trim_start().len();
            let before = line[..begins].replace('\t', "    ").replace(' ', "\u{a0}");
            let words = line.split([' ', '\t']).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
            if words.is_empty() { words } else { before + &words }
        };
        text.trim_end().trim_start_matches('\n').lines().map(line).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn what_was_written_is_shown() {
        const PIECES: [&str; 62] = [
            "\\", "`", "``", "```", "~~~", "*", "**", "_", "__", "#", "# ", "## ", "+ ", "- ", "-", "---", "===", "=",
            "> ", ">", "<", "<b>", "</b>", "<!--", "-->", "<?", "|", "|-|", "~", "~~", "$", "$$", "&", "&amp;",
            "&#35;", "[", "]", "[x]", "[a](b)", "![a](b)", "[^1]", "[a]: b", "(", ")", "1.", "12) ", "{", "}", "@",
            "a@b.org", "www.a.org", "WWW.a.org", "http://a.org", "https://a.org/b_c_", "mailto:a@b.org", ":smile:",
            "^", "!", ".", "é“…”", "word", "two words",
        ];
        let cx = gpui_kit::TestAppContext::single();
        let mut state = 7_u64;
        let mut next = |most: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) as usize % most
        };
        for round in 0..20_000 {
            let mut text = String::new();
            for _ in 0..=next(9) {
                text.push_str(PIECES[next(PIECES.len())]);
                text.push_str(["", "", " ", "  ", "\n", "\n\n", "\n   ", "\n\t", "\n     "][next(9)]);
            }
            let parts = parts(&text).expect("it is short");
            assert_eq!(parts.len(), 1);
            let view = cx.update(|cx| cx.new(|cx| TextViewState::markdown(&parts[0], cx)));
            let is = cx.update(|cx| view.read(cx).rendered_text().as_str().to_owned());
            let is = is.lines().map(|l| l.trim_end_matches(' ')).collect::<Vec<_>>().join("\n");
            assert_eq!(is, shown(&text), "{round}: {text:?} as {:?}", parts[0]);
        }
    }

    #[test]
    fn a_long_text_is_cut_between_lines() {
        let text = "A line of it, and then another one.\n".repeat(600);
        let parts = parts(&text).expect("its lines are short");
        assert!(parts.len() > 4 && parts.iter().all(|p| p.len() <= PART && p.starts_with('A') && p.ends_with("one.")));
        assert_eq!(parts.join("\\\n").matches("another one.").count(), 600);
        assert_eq!(super::parts(&"word ".repeat(PART)), None);
    }
}
