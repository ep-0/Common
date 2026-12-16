//! YAML front matter, recognized by the same strict rule as `cb_text::md` (whose function is private), so the HTML
//! and DOCX exports, the save-time reconcile, the outline and the counts agree on where the essay's text starts.
//!
//! Neither Markdown library is asked to find front matter: pulldown-cmark's YAML metadata blocks are recognized at
//! any block start (a `---` section break followed by text would swallow everything up to the next `---` or `...`
//! line), and comrak's `front_matter_delimiter` takes any opening `---` line followed by text, so an essay that opens
//! with a rule would lose its first section.

/// `md` without its front matter.
pub(crate) fn body(md: &str) -> &str {
    &md[len(md)..]
}

/// The byte length of the document's YAML front matter, closing line included (0 when there is none).
///
/// Front matter needs all of: a first line that is exactly `---`; a first content line `key:`
/// (`[A-Za-z_][A-Za-z0-9_-]*:` then whitespace or the end of the line); no blank line; every other line a `key:`
/// line, an indented line, a `- ` list item or a `#` comment; and a closing `---` or `...` line. Trailing spaces on
/// the delimiter lines are allowed. (The rule of `cb_text::md`.)
pub(crate) fn len(text: &str) -> usize {
    if !text.starts_with("---") {
        return 0;
    }
    let mut all = lines(text);
    let Some(open) = all.next() else {
        return 0;
    };
    if text[open.start..open.content_end].trim_end_matches([' ', '\t']) != "---" {
        return 0;
    }
    for (n, line) in all.enumerate() {
        let s = &text[line.start..line.content_end];
        let delimiter = s.trim_end_matches([' ', '\t']);
        if n > 0 && (delimiter == "---" || delimiter == "...") {
            return line.next.min(text.len());
        }
        let yaml = is_yaml_key_line(s)
            || (n > 0
                && ((s.starts_with([' ', '\t']) && !is_blank(s))
                    || s.starts_with('#')
                    || s == "-"
                    || s.starts_with("- ")));
        if !yaml {
            return 0;
        }
    }
    0
}

/// A YAML mapping line: `key:` followed by whitespace or the end of the line.
fn is_yaml_key_line(line: &str) -> bool {
    let mut chars = line.char_indices();
    if !chars
        .next()
        .is_some_and(|(_, c)| c.is_ascii_alphabetic() || c == '_')
    {
        return false;
    }
    for (i, c) in chars {
        if c == ':' {
            let after = &line[i + 1..];
            return after.is_empty() || after.starts_with(char::is_whitespace);
        }
        if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            return false;
        }
    }
    false
}

fn is_blank(s: &str) -> bool {
    s.chars().all(char::is_whitespace)
}

/// One line of a text: `start..content_end` is the line without its terminator (`\n` or `\r\n`); `next` is where the
/// following line starts.
#[derive(Clone, Copy, Debug)]
struct Line {
    start: usize,
    content_end: usize,
    next: usize,
}

fn lines(text: &str) -> impl Iterator<Item = Line> + '_ {
    let mut pos = 0;
    std::iter::from_fn(move || {
        if pos > text.len() || (pos == text.len() && pos != 0 && text.ends_with('\n')) {
            return None;
        }
        let start = pos;
        let (content_end, next) = match text[start..].find('\n') {
            Some(i) => {
                let nl = start + i;
                let ce = if nl > start && text.as_bytes()[nl - 1] == b'\r' {
                    nl - 1
                } else {
                    nl
                };
                (ce, nl + 1)
            }
            None => (text.len(), text.len() + 1),
        };
        pos = next;
        Some(Line {
            start,
            content_end,
            next,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_front_matter() {
        let yes = [
            ("---\ntitle: x\n---\n\nBody", "\nBody"),
            ("---  \r\ntitle: x\r\nlist:\r\n- a\r\n...\r\nBody", "Body"),
            ("---\ntitle:\n  nested: 1\n# comment\n---", ""),
        ];
        for (text, rest) in yes {
            assert_eq!(body(text), rest, "{text:?}");
        }
        let no = [
            "",
            "No front matter.",
            // An essay that opens with a rule keeps its first section.
            "---\nIntro paragraph.\n\n---\nMore.",
            "---\ntitle: x\n\n---\n",
            "---\ntitle: x\nnever closed",
            "--- x\ntitle: y\n---\n",
            "---\n---\n",
        ];
        for text in no {
            assert_eq!(len(text), 0, "{text:?}");
        }
    }

    /// The rule is the one `cb_text::md` uses: a citation inside what it takes as front matter is not a citation.
    #[test]
    fn agrees_with_cb_text() {
        for (head, front) in [
            ("---\ntitle: [@k]\n---\n", true),
            ("---\ntitle: x\nref: [@k]\n...\n", true),
            ("---\n[@k] opens with a rule\n\n---\n", false),
            ("---\ntitle: x\n\nref: [@k]\n---\n", false),
            ("---\n- [@k]\n---\n", false),
        ] {
            let text = format!("{head}Body.");
            assert_eq!(len(&text) > 0, front, "{text:?}");
            assert_eq!(
                cb_text::md::cite_keys(&text).is_empty(),
                front,
                "cb_text disagrees on {text:?}"
            );
        }
    }
}
