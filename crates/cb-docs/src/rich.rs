//! Lightly styled text (plain, italic, links) for citations and bibliography entries, rendered as Markdown, HTML or
//! DOCX runs. Everything here escapes what it renders: author names and titles come from scholarly sources and the
//! book, never from the essay's own Markdown.

use std::fmt::Write as _;

/// One run of styled text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    Text(String),
    Italic(String),
    /// Markdown written by the user (a citation's locator), kept as written in Markdown and shown as text elsewhere.
    Markdown(String),
    /// A link whose visible text is `text`.
    Link {
        text: String,
        url: String,
    },
}

/// A sequence of [`Span`]s.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rich {
    spans: Vec<Span>,
}

impl Rich {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Appends plain text (merged into a preceding plain span).
    pub(crate) fn text(&mut self, s: &str) -> &mut Self {
        if s.is_empty() {
            return self;
        }
        if let Some(Span::Text(last)) = self.spans.last_mut() {
            last.push_str(s);
        } else {
            self.spans.push(Span::Text(s.to_owned()));
        }
        self
    }

    /// Appends italic text.
    pub(crate) fn italic(&mut self, s: &str) -> &mut Self {
        if !s.is_empty() {
            self.spans.push(Span::Italic(s.to_owned()));
        }
        self
    }

    /// Appends Markdown written by the user, unescaped.
    pub(crate) fn markdown(&mut self, s: &str) -> &mut Self {
        if !s.is_empty() {
            self.spans.push(Span::Markdown(s.to_owned()));
        }
        self
    }

    /// Appends a link showing `text`.
    pub(crate) fn link(&mut self, text: &str, url: &str) -> &mut Self {
        if !url.is_empty() {
            self.spans.push(Span::Link {
                text: text.to_owned(),
                url: url.to_owned(),
            });
        }
        self
    }

    /// Appends every span of `other`.
    pub(crate) fn append(&mut self, other: &Rich) -> &mut Self {
        for span in &other.spans {
            match span {
                Span::Text(s) => {
                    self.text(s);
                }
                other => self.spans.push(other.clone()),
            }
        }
        self
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.spans.iter().all(|s| match s {
            Span::Text(t) | Span::Italic(t) | Span::Markdown(t) => t.is_empty(),
            Span::Link { text, .. } => text.is_empty(),
        })
    }

    pub(crate) fn spans(&self) -> &[Span] {
        &self.spans
    }

    /// The text without styling.
    pub(crate) fn plain(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            match span {
                Span::Text(t) | Span::Italic(t) | Span::Markdown(t) => out.push_str(t),
                Span::Link { text, .. } => out.push_str(text),
            }
        }
        out
    }

    /// Appends `.` unless the text already ends with `.`, `?` or `!` (also inside a closing quote).
    pub(crate) fn terminate(&mut self) -> &mut Self {
        if !self.is_empty() && !ends_sentence(&self.plain()) {
            self.text(".");
        }
        self
    }

    /// Markdown: plain text escaped, italics as `*..*`, links as autolinks (`<url>`) or `[text](<url>)`.
    pub(crate) fn to_markdown(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            match span {
                Span::Text(t) => out.push_str(&escape_markdown(t)),
                Span::Markdown(t) => out.push_str(t),
                Span::Italic(t) => {
                    // Emphasis cannot start or end with whitespace; keep it outside the markers.
                    let lead = &t[..t.len() - t.trim_start().len()];
                    let trail = &t[t.trim_end().len()..];
                    let core = t.trim();
                    out.push_str(lead);
                    if !core.is_empty() {
                        out.push('*');
                        out.push_str(&escape_markdown(core));
                        out.push('*');
                    }
                    out.push_str(trail);
                }
                Span::Link { text, url } => {
                    let safe = markdown_url(url);
                    if text == url {
                        let _ = write!(out, "<{safe}>");
                    } else {
                        let _ = write!(out, "[{}](<{safe}>)", escape_markdown(text));
                    }
                }
            }
        }
        out
    }

    /// HTML: escaped text, `<i>` for italics, `<a href>` for links.
    pub(crate) fn to_html(&self) -> String {
        let mut out = String::new();
        for span in &self.spans {
            match span {
                Span::Text(t) | Span::Markdown(t) => out.push_str(&escape_html(t)),
                Span::Italic(t) => {
                    let _ = write!(out, "<i>{}</i>", escape_html(t));
                }
                Span::Link { text, url } if is_web_url(url) => {
                    let _ = write!(
                        out,
                        "<a href=\"{}\">{}</a>",
                        escape_html(url),
                        escape_html(text)
                    );
                }
                // Not a web address (e.g. `javascript:`): shown, never linked.
                Span::Link { text, .. } => out.push_str(&escape_html(text)),
            }
        }
        out
    }
}

/// The name of a tag the editor writes for formatting (`u`, `strong`, `em`, `del`) and whether it opens, for exactly
/// those tags without attributes.
pub(crate) fn formatting_tag(tag: &str) -> Option<(&'static str, bool)> {
    let inner = tag.strip_prefix('<')?.strip_suffix('>')?;
    let (name, open) = match inner.strip_prefix('/') {
        Some(name) => (name, false),
        None => (inner, true),
    };
    let known = ["u", "strong", "em", "del"].into_iter().find(|k| *k == name)?;
    Some((known, open))
}

/// True for `http:`, `https:`, `mailto:` and `ftp:` addresses: the only links written into HTML and DOCX.
pub(crate) fn is_web_url(url: &str) -> bool {
    let url = url.trim_start();
    ["http://", "https://", "mailto:", "ftp://"]
        .iter()
        .any(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
}

/// True when `s` (trimmed) ends a sentence: `.`, `?`, `!` or `…`, also before closing quotes or brackets.
pub(crate) fn ends_sentence(s: &str) -> bool {
    s.trim_end()
        .trim_end_matches(['"', '\'', '\u{201D}', '\u{2019}', ')', ']', '*'])
        .ends_with(['.', '?', '!', '\u{2026}'])
}

/// A URL made safe inside `<..>` in Markdown (no spaces or angle brackets).
fn markdown_url(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '<' => out.push_str("%3C"),
            '>' => out.push_str("%3E"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Backslash-escapes the characters that would turn plain text into Markdown syntax (emphasis, code, links, HTML,
/// tables, strikethrough, Pandoc citations and entities).
pub(crate) fn escape_markdown(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for (i, c) in s.char_indices() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '@' => {
                out.push('\\');
                out.push(c);
            }
            '&' if looks_like_entity(&s[i + 1..]) => out.push_str("\\&"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// `rest` (the text after an `&`) starts like an HTML entity (`amp;`, `#38;`, `#x26;`).
fn looks_like_entity(rest: &str) -> bool {
    let Some(end) = rest.find(';') else {
        return false;
    };
    end > 0
        && end <= 32
        && rest[..end]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '#')
}

/// Escapes a line start that Markdown would read as a block marker (list item, heading, block quote, setext or
/// thematic break), so a bibliography entry stays a plain paragraph.
pub(crate) fn guard_block_start(s: String) -> String {
    if s.starts_with(['-', '+', '=', '#', '>']) {
        return format!("\\{s}");
    }
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=9).contains(&digits) && matches!(s.as_bytes().get(digits), Some(b'.' | b')')) {
        let (num, rest) = s.split_at(digits);
        return format!("{num}\\{rest}");
    }
    s
}

/// Escapes `&`, `<`, `>`, `"` and `'` for HTML text and attribute values.
pub(crate) fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Percent-encodes everything except ASCII letters, digits and `-._~:/` (for URL fragments built from cite keys).
pub(crate) fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b':' | b'/') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// A JSON-style double-quoted string, which is also a valid YAML double-quoted scalar.
pub(crate) fn yaml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{FEFF}') => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_rendering_escapes_text() {
        let mut r = Rich::new();
        r.text("Smith, J. *2020* [x] a_b <c> @d & e &amp; ")
            .italic("Title: *Sub*")
            .text(". ")
            .link("https://e.org/a b", "https://e.org/a b")
            .text(" ")
            .link("site", "https://e.org/x");
        assert_eq!(
            r.to_markdown(),
            "Smith, J. \\*2020\\* \\[x\\] a\\_b \\<c\\> \\@d & e \\&amp; *Title: \\*Sub\\**. \
             <https://e.org/a%20b> [site](<https://e.org/x>)"
        );
        assert_eq!(
            r.plain(),
            "Smith, J. *2020* [x] a_b <c> @d & e &amp; Title: *Sub*. https://e.org/a b site"
        );
    }

    #[test]
    fn italic_whitespace_stays_outside_the_markers() {
        let mut r = Rich::new();
        r.text("a").italic(" b ").text("c");
        assert_eq!(r.to_markdown(), "a *b* c");
    }

    #[test]
    fn html_rendering_escapes_text_and_attributes() {
        let mut r = Rich::new();
        r.text("Tom & \"Jerry\" <3 ")
            .italic("It's")
            .link("x", "https://e.org/?a=1&b=\"2\"");
        assert_eq!(
            r.to_html(),
            "Tom &amp; &quot;Jerry&quot; &lt;3 <i>It&#39;s</i>\
             <a href=\"https://e.org/?a=1&amp;b=&quot;2&quot;\">x</a>"
        );
    }

    #[test]
    fn terminate_adds_a_period_only_when_needed() {
        for (text, want) in [
            ("Seneca", "Seneca."),
            ("J.", "J."),
            ("What?", "What?"),
            ("\u{201C}Title.\u{201D}", "\u{201C}Title.\u{201D}"),
            ("", ""),
        ] {
            let mut r = Rich::new();
            r.text(text).terminate();
            assert_eq!(r.plain(), want, "{text:?}");
        }
        let mut r = Rich::new();
        r.italic("Why Not?").terminate();
        assert_eq!(r.to_markdown(), "*Why Not?*");
    }

    #[test]
    fn block_starts_are_guarded() {
        assert_eq!(guard_block_start("1984. Novel".into()), "1984\\. Novel");
        assert_eq!(guard_block_start("- dash".into()), "\\- dash");
        assert_eq!(guard_block_start("# hash".into()), "\\# hash");
        assert_eq!(guard_block_start("Plain 1.".into()), "Plain 1.");
        assert_eq!(guard_block_start("12345678901. x".into()), "12345678901. x");
    }

    #[test]
    fn helpers() {
        assert_eq!(percent_encode("a b#c%d/é"), "a%20b%23c%25d/%C3%A9");
        assert_eq!(
            yaml_string("say \"hi\"\\\n\u{1}"),
            "\"say \\\"hi\\\"\\\\\\n\\u0001\""
        );
        assert!(ends_sentence("Done.\u{201D}"));
        assert!(!ends_sentence("Done"));
    }
}
