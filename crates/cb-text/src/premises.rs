//! Numbered premises as a reader sees them. In an essay's file a premise is a paragraph that begins with `(@label)` and
//! a reference to it is the same in running text (Pandoc's numbered examples); on the page both are a number in brackets.
//! `cb-richtext` (premises.rs) is the editor's side of this.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use pulldown_cmark::{Event, Tag, TagEnd};

/// The label at the start of `text` with its brackets: their length and the label.
fn label_at(text: &str) -> Option<(usize, &str)> {
    let rest = text.strip_prefix("(@")?;
    let label = &rest[..rest.find(')')?];
    let first = label.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    let fits = first && label.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'));
    fits.then_some((label.len() + "(@)".len(), label))
}

/// The labels the editor gives (`p-` and five letters or digits). One without a premise refers to nothing any more.
fn is_own(label: &str) -> bool {
    let rest = label.strip_prefix("p-").unwrap_or_default();
    rest.len() == 5 && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// `md` with the numbers in place of the labels, and `after` behind the number of each premise (to find it by).
#[must_use]
pub fn numbered<'a>(md: &'a str, after: &str) -> Cow<'a, str> {
    rewritten(md, |number, premise| {
        let number = number.map_or("?".to_owned(), |n| n.to_string());
        format!("({number}){}", if premise { after } else { "" })
    })
}

/// `md` with `with(number, is a premise)` in place of each label. A reference to nothing has no number.
pub(crate) fn rewritten(md: &str, with: impl Fn(Option<usize>, bool) -> String) -> Cow<'_, str> {
    if !md.contains("(@") {
        return Cow::Borrowed(md);
    }
    let mut numbers: HashMap<&str, usize> = HashMap::new();
    let mut count = 0;
    // Where labels stand: the premise's own ones with their number.
    let mut found: Vec<(Range<usize>, Option<usize>)> = Vec::new();
    let mut texts: Vec<Range<usize>> = Vec::new();
    let (mut inside, mut code) = (0usize, 0usize);
    for (event, range) in crate::md::parser(md) {
        match event {
            Event::Start(Tag::Paragraph) if inside == 0 => {
                if let Some((len, label)) = label_at(&md[range.start..])
                    && md[range.start + len..].chars().next().is_none_or(|c| matches!(c, ' ' | '\n' | '\r'))
                {
                    count += 1;
                    numbers.entry(label).or_insert(count);
                    found.push((range.start..range.start + len, Some(count)));
                }
            }
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::FootnoteDefinition(_)) => inside += 1,
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::FootnoteDefinition) => {
                inside = inside.saturating_sub(1);
            }
            Event::Start(Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::Link { .. } | Tag::Image { .. }) => code += 1,
            Event::End(TagEnd::CodeBlock | TagEnd::HtmlBlock | TagEnd::Link | TagEnd::Image) => code = code.saturating_sub(1),
            Event::Text(_) if code == 0 => match texts.last_mut() {
                // One text can come in pieces.
                Some(last) if last.end == range.start => last.end = range.end,
                _ => texts.push(range),
            },
            _ => {}
        }
    }
    for text in texts {
        for (at, _) in md[text.clone()].match_indices("(@") {
            let at = text.start + at;
            let Some((len, label)) = label_at(&md[at..text.end]) else { continue };
            if found.iter().any(|(r, _)| r.start == at) {
                continue;
            }
            match numbers.get(label) {
                Some(n) => found.push((at..at + len, Some(*n))),
                None if is_own(label) => found.push((at..at + len, None)),
                None => {}
            }
        }
    }
    let premises = found.iter().take(count).map(|(r, _)| r.start).collect::<Vec<_>>();
    found.sort_by_key(|(r, _)| r.start);
    let mut out = String::with_capacity(md.len());
    let mut from = 0;
    for (r, number) in found {
        out.push_str(&md[from..r.start]);
        out.push_str(&with(number, premises.contains(&r.start)));
        from = r.end;
    }
    out.push_str(&md[from..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_become_numbers() {
        let md = "# T\n\n(@one) All men.\n\n(@p-a1b2c) **A** man (@one).\n\nFrom (@one) and (@p-a1b2c), not (@p-zzzzz) or (@plato)[^1].\n\n\
                  - (@one) in a list\n\n`(@one)` [x](@one)\n\n\\(@one) begins.\n\n[^1]: See (@p-a1b2c).\n";
        assert_eq!(
            numbered(md, "|"),
            "# T\n\n(1)| All men.\n\n(2)| **A** man (1).\n\nFrom (1) and (2), not (?) or (@plato)[^1].\n\n\
             - (1) in a list\n\n`(@one)` [x](@one)\n\n\\(1) begins.\n\n[^1]: See (2).\n"
        );
        assert!(matches!(numbered("no labels (here)", "|"), Cow::Borrowed(_)));
    }

    #[test]
    fn numbers_are_read_but_not_counted() {
        let md = "(@a) One two.\n\nBy (@a) three [?find four words here].\n";
        assert_eq!(crate::md::strip_markup(md), "(1) One two.\n\nBy (1) three [?find four words here].");
        assert_eq!(crate::md::counts(md).words, 4);
    }
}
