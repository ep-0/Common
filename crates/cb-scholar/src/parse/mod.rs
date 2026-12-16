//! Pure, fixture-tested response parsers (DESIGN §4.10). Every parser returns normalized [`Resource`]s
//! (HTML and JATS stripped, snippets cut to 300 characters on a word boundary) or [`SourceError::Parse`].
//!
//! Ownership (§13): `openalex.rs` and `wikimedia.rs` belong to scholar-core; `sep.rs`, `iep.rs`, `openlibrary.rs` and
//! `optin.rs` belong to scholar-sources.
//!
//! Parsers do not know the query that produced a response, so the [`SourceHit`]s they emit carry an empty `query`;
//! the hub fills it in (and adds a hit to a resource that has none).
//!
//! [`Resource`]: cb_types::Resource
//! [`SourceHit`]: cb_types::SourceHit
//! [`SourceError::Parse`]: crate::SourceError::Parse

mod iep;
mod openalex;
mod openlibrary;
mod optin;
mod sep;
mod wikimedia;

pub use self::iep::iep;
pub use self::openalex::{openalex, rebuild_abstract};
pub use self::openlibrary::openlibrary;
pub use self::optin::{arxiv, core, crossref, doaj, europepmc, semantic_scholar};
pub use self::sep::sep_search;
pub use self::wikimedia::{
    WikiquoteSection, wikidata_search, wikipedia, wikiquote_search, wikiquote_section_of,
};

pub(crate) use self::wikimedia::{
    SectionInfo, WikiquotePage, is_qid, locate_quote, match_tokens, page_facts, wikiquote_page,
};

/// The longest snippet stored for a resource (§8.6 Normalization).
pub(crate) const SNIPPET_CHARS: usize = 300;

/// Plain text of an HTML or JATS fragment: tags dropped, entities decoded, whitespace collapsed. Text without markup
/// is only whitespace-collapsed.
pub(crate) fn clean_text(s: &str) -> String {
    if !s.contains(['<', '&']) {
        return collapse_ws(s);
    }
    match html2text::config::plain_no_decorate()
        .allow_width_overflow()
        .string_from_read(s.as_bytes(), 100_000)
    {
        Ok(text) => collapse_ws(&text),
        Err(e) => {
            tracing::debug!(error = %e, "html2text failed; stripping tags by hand");
            collapse_ws(&strip_tags(s))
        }
    }
}

/// Removes `<...>` tags and decodes the common entities (a fallback when html2text fails).
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    decode_entities(&out)
}

/// Decodes the HTML entities that appear in API snippets and wikitext (named basics plus numeric references).
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let name = &tail[1..end];
        let decoded = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            "ndash" => Some('\u{2013}'),
            "mdash" => Some('\u{2014}'),
            "hellip" => Some('\u{2026}'),
            "lsquo" => Some('\u{2018}'),
            "rsquo" => Some('\u{2019}'),
            "ldquo" => Some('\u{201C}'),
            "rdquo" => Some('\u{201D}'),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Collapses every run of whitespace (including non-breaking spaces) to one space and trims.
pub(crate) fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuts `s` to at most `max` characters on a word boundary, adding `…` when something was cut.
pub(crate) fn cut_snippet(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let budget = max.saturating_sub(1);
    let mut end = 0;
    let mut last_space = None;
    for (n, (i, c)) in s.char_indices().enumerate() {
        if n >= budget {
            break;
        }
        if c.is_whitespace() {
            last_space = Some(i);
        }
        end = i + c.len_utf8();
    }
    let cut = match last_space {
        Some(sp) if sp > 0 => &s[..sp],
        _ => &s[..end],
    };
    format!(
        "{}\u{2026}",
        cut.trim_end_matches(|c: char| c.is_whitespace() || c == ',')
    )
}

/// A cleaned, cut snippet, or `None` when nothing is left.
pub(crate) fn snippet(raw: &str) -> Option<String> {
    let text = clean_text(raw);
    (!text.is_empty()).then(|| cut_snippet(&text, SNIPPET_CHARS))
}

/// A JSON parse failure as [`SourceError::Parse`](crate::SourceError::Parse), naming the source.
pub(crate) fn json_error(source: &str, e: &serde_json::Error) -> crate::SourceError {
    crate::SourceError::Parse(format!("{source}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_text_strips_html_and_jats() {
        assert_eq!(
            clean_text("we <span class=\"searchmatch\">suffer</span> more &amp; often"),
            "we suffer more & often"
        );
        assert_eq!(
            clean_text("<jats:p>Procrastination is <jats:italic>common</jats:italic>.</jats:p>"),
            "Procrastination is common."
        );
        assert_eq!(clean_text("  plain\n text  "), "plain text");
        assert_eq!(clean_text("Seneca&#039;s son"), "Seneca's son");
    }

    #[test]
    fn entities() {
        assert_eq!(
            decode_entities("a &amp; b &#8211; c &#x2014; d"),
            "a & b \u{2013} c \u{2014} d"
        );
        assert_eq!(decode_entities("AT&T; & more"), "AT&T; & more");
        assert_eq!(decode_entities("1&ndash;7"), "1\u{2013}7");
    }

    #[test]
    fn snippets_are_cut_on_a_word_boundary() {
        let long = "word ".repeat(100);
        let s = cut_snippet(long.trim(), 300);
        assert!(s.chars().count() <= 300, "{}", s.chars().count());
        assert!(s.ends_with("word\u{2026}"));
        assert_eq!(cut_snippet("short text", 300), "short text");
        let one = "x".repeat(400);
        assert_eq!(cut_snippet(&one, 300).chars().count(), 300);
        assert_eq!(snippet("  "), None);
    }
}
