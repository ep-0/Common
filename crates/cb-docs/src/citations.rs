//! Pandoc citations in essay Markdown, found with `cb_text::md::cite_keys` (so export, the save-time reconcile and
//! hover agree on what a citation is) and rewritten in a citation style for export.

use std::collections::HashMap;
use std::ops::Range;

use crate::cite::{self, BibItem, Rendered};
use crate::rich;

/// One `;`-separated item of a citation: `see -@key, p. 3`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item<'a> {
    /// Text before the key ("see"), trimmed; Markdown as written.
    pub(crate) prefix: &'a str,
    pub(crate) key: String,
    /// `-@key`: the author is already named in the sentence.
    pub(crate) suppress_author: bool,
    /// Text after the key without its leading comma ("p. 3"), if any.
    pub(crate) locator: Option<&'a str>,
    /// The whole item, trimmed.
    pub(crate) raw: &'a str,
}

/// One bracketed citation and its items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Citation<'a> {
    /// Byte range of the brackets in the document.
    pub(crate) range: Range<usize>,
    pub(crate) items: Vec<Item<'a>>,
}

/// Every citation of `md`, in document order.
pub(crate) fn find(md: &str) -> Vec<Citation<'_>> {
    let keys = cb_text::md::cite_keys(md);
    let mut out = Vec::new();
    let mut i = 0;
    while i < keys.len() {
        let range = keys[i].1.clone();
        let mut expected = Vec::new();
        while i < keys.len() && keys[i].1 == range {
            expected.push(keys[i].0.as_str());
            i += 1;
        }
        let Some(content) = md.get(range.start + 1..range.end.saturating_sub(1)) else {
            continue;
        };
        let items: Option<Vec<Item<'_>>> = content.split(';').map(parse_item).collect();
        match items {
            Some(items)
                if items
                    .iter()
                    .map(|it| it.key.as_str())
                    .eq(expected.iter().copied()) =>
            {
                out.push(Citation { range, items });
            }
            _ => tracing::debug!(
                start = range.start,
                "a citation could not be split into items; it is exported as written"
            ),
        }
    }
    out
}

/// One citation item, mirroring the key rules of `cb_text::md` (a key starts at an `@` at the start of the item or
/// after whitespace or `-`; `@{...}` keys are braced).
fn parse_item(item: &str) -> Option<Item<'_>> {
    let mut prev: Option<char> = None;
    for (i, c) in item.char_indices() {
        if c == '@' && prev.is_none_or(|p| p.is_whitespace() || p == '-') {
            let rest = &item[i + 1..];
            let (key, key_end) = if let Some(braced) = rest.strip_prefix('{') {
                let close = braced.find('}')?;
                let key = &braced[..close];
                if key.trim().is_empty() || key.contains('\n') {
                    return None;
                }
                (key.to_owned(), i + 2 + close + 1)
            } else {
                let mut chars = rest.char_indices();
                let (_, first) = chars.next()?;
                if !(first.is_alphanumeric() || first == '_') {
                    prev = Some(c);
                    continue;
                }
                let mut end = first.len_utf8();
                for (j, d) in chars {
                    if d.is_alphanumeric() || d == '_' || cite::is_key_punct(d) {
                        end = j + d.len_utf8();
                    } else {
                        break;
                    }
                }
                let key = rest[..end].trim_end_matches(cite::is_key_punct);
                (key.to_owned(), i + 1 + key.len())
            };
            let suppress_author = prev == Some('-');
            let prefix_end = if suppress_author { i - 1 } else { i };
            let suffix = item[key_end..].trim();
            let locator = suffix.strip_prefix(',').unwrap_or(suffix).trim();
            return Some(Item {
                prefix: item[..prefix_end].trim(),
                key,
                suppress_author,
                locator: (!locator.is_empty()).then_some(locator),
                raw: item.trim(),
            });
        }
        prev = Some(c);
    }
    None
}

/// `md` with its citations rendered, and the cited items in order of first citation.
pub(crate) struct Rewritten<'b> {
    pub(crate) text: String,
    pub(crate) cited: Vec<&'b BibItem>,
}

/// The items of `bib` cited in `md`, in order of first citation (unknown keys skipped).
pub(crate) fn cited<'b>(md: &str, bib: &'b [BibItem]) -> Vec<&'b BibItem> {
    let index = index(bib);
    let mut out: Vec<&BibItem> = Vec::new();
    for c in find(md) {
        for it in &c.items {
            if let Some(&b) = index.get(it.key.as_str())
                && !out.iter().any(|o| o.key == b.key)
            {
                out.push(b);
            }
        }
    }
    out
}

fn index(bib: &[BibItem]) -> HashMap<&str, &BibItem> {
    let mut index = HashMap::with_capacity(bib.len());
    for b in bib {
        index.entry(b.key.as_str()).or_insert(b);
    }
    index
}

/// Renders every citation of `md` whose keys are in `bib` in `style`.
///
/// Known items become "(see Seneca 1917, 13; Smith 2020)"; with `anchors`, each item's text links to `#ref-<key>`,
/// the id of its bibliography entry in HTML. An unknown key keeps its item text, and a citation with no known key is
/// left exactly as written, so nothing the writer typed disappears. A citation that renders empty (MLA `[-@key]`
/// without a locator) is removed with the space before it.
pub(crate) fn rewrite<'b>(
    md: &str,
    bib: &'b [BibItem],
    style: Rendered,
    anchors: bool,
) -> Rewritten<'b> {
    let index = index(bib);
    let mut text = String::with_capacity(md.len() + md.len() / 8);
    let mut cited: Vec<&BibItem> = Vec::new();
    let mut at = 0;
    for c in find(md) {
        let mut parts: Vec<String> = Vec::new();
        let mut known = 0;
        for it in &c.items {
            let Some(&b) = index.get(it.key.as_str()) else {
                parts.push(it.raw.to_owned());
                continue;
            };
            known += 1;
            if !cited.iter().any(|o| o.key == b.key) {
                cited.push(b);
            }
            let inner = cite::inline_rich(b, style, it.locator, it.suppress_author).to_markdown();
            let inner = if anchors && !inner.is_empty() {
                format!("[{inner}](#ref-{})", rich::percent_encode(&b.key))
            } else {
                inner
            };
            let part = match (it.prefix.is_empty(), inner.is_empty()) {
                (true, _) => inner,
                (false, true) => it.prefix.to_owned(),
                (false, false) => format!("{} {inner}", it.prefix),
            };
            if !part.is_empty() {
                parts.push(part);
            }
        }
        if known == 0 {
            continue;
        }
        text.push_str(&md[at..c.range.start]);
        if parts.is_empty() {
            if text.ends_with(' ') {
                text.pop();
            }
        } else {
            text.push('(');
            text.push_str(&parts.join("; "));
            text.push(')');
        }
        at = c.range.end;
    }
    text.push_str(&md[at..]);
    Rewritten { text, cited }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bib() -> Vec<BibItem> {
        vec![
            BibItem {
                key: "seneca-letters-13".into(),
                authors: vec!["Seneca".into()],
                year: Some(1917),
                title: "Moral Letters".into(),
                ..BibItem::default()
            },
            BibItem {
                key: "smith-2020".into(),
                authors: vec!["Jane Smith".into()],
                year: Some(2020),
                title: "Virtue".into(),
                ..BibItem::default()
            },
        ]
    }

    #[test]
    fn items_match_cb_text_keys() {
        let docs = [
            "A [@seneca-letters-13] b.",
            "Multi [see @a, p. 3; -@b; @{key with spaces}, chap. 2].",
            "Emails a@b.com and [@x.y.] and [-@z]",
            "`[@code]` and [@real]",
            "[not a cite](url) and [@k, 3--5]",
        ];
        for doc in docs {
            let mine: Vec<(String, Range<usize>)> = find(doc)
                .into_iter()
                .flat_map(|c| {
                    let range = c.range.clone();
                    c.items.into_iter().map(move |i| (i.key, range.clone()))
                })
                .collect();
            assert_eq!(mine, cb_text::md::cite_keys(doc), "{doc}");
        }
        let c = &find("[see @a, p. 3; -@b]")[0];
        assert_eq!(c.items[0].prefix, "see");
        assert_eq!(c.items[0].locator, Some("p. 3"));
        assert!(!c.items[0].suppress_author);
        assert!(c.items[1].suppress_author);
        assert_eq!(c.items[1].prefix, "");
        assert_eq!(c.items[1].locator, None);
    }

    #[test]
    fn rewrite_renders_known_items() {
        let bib = bib();
        let md = "As Seneca says [-@seneca-letters-13, 13], fear [see @seneca-letters-13; @smith-2020, pp. 3-4] \
                  and [@unknown]. Also [@seneca-letters-13; @gone].";
        let rw = rewrite(md, &bib, Rendered::Chicago, false);
        assert_eq!(
            rw.text,
            "As Seneca says (1917, 13), fear (see Seneca 1917; Smith 2020, 3\u{2013}4) and [@unknown]. \
             Also (Seneca 1917; @gone)."
        );
        let keys: Vec<&str> = rw.cited.iter().map(|b| b.key.as_str()).collect();
        assert_eq!(keys, ["seneca-letters-13", "smith-2020"]);
        assert_eq!(cited(md, &bib).len(), 2);
    }

    #[test]
    fn rewrite_with_anchors_and_empty_citations() {
        let bib = bib();
        let rw = rewrite("Seneca [@seneca-letters-13].", &bib, Rendered::Apa, true);
        assert_eq!(rw.text, "Seneca ([Seneca, 1917](#ref-seneca-letters-13)).");
        let rw = rewrite(
            "Seneca says so [-@seneca-letters-13].",
            &bib,
            Rendered::Mla,
            false,
        );
        assert_eq!(rw.text, "Seneca says so.");
        // A locator is the writer's Markdown and stays so; metadata is escaped.
        let rw = rewrite(
            "[@seneca-letters-13, *passim*]",
            &bib,
            Rendered::Chicago,
            false,
        );
        assert_eq!(rw.text, "(Seneca 1917, *passim*)");
        let untouched = "No citations, just @mentions and [brackets].";
        assert_eq!(
            rewrite(untouched, &bib, Rendered::Mla, false).text,
            untouched
        );
    }
}
