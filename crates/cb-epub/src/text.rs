//! The words of a chapter: its XHTML taken apart into headings, paragraphs and paragraphs of block quotations, with
//! the italics kept. Everything else (pictures, scripts, styles, note numbers) is left out.

use std::borrow::Cow;
use std::collections::HashMap;

use roxmltree::Node;

use crate::{Block, Kind, Span};

/// Elements deeper than this are left out: a hostile book could nest them until the stack runs out.
const DEEPEST: usize = 200;
const OPS: &str = "http://www.idpf.org/2007/ops";

/// The bytes of a part as text: UTF-8 mostly, UTF-16 sometimes.
pub(crate) fn decoded(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], little: bool| {
        let units = bytes.chunks_exact(2).map(|c| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
        char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect::<String>()
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// HTML's names for letters, which XML does not know, as numbers. A name not known here is taken out.
pub(crate) fn with_numbered_letters(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name_len = rest[1..].bytes().take(32).take_while(u8::is_ascii_alphanumeric).count();
        let named = name_len > 0 && rest.as_bytes().get(1 + name_len) == Some(&b';') && rest.as_bytes()[1].is_ascii_alphabetic();
        if !named {
            out.push('&');
            rest = &rest[1..];
            continue;
        }
        let name = &rest[1..1 + name_len];
        match name {
            "amp" | "lt" | "gt" | "quot" | "apos" => out.push_str(&rest[..name_len + 2]),
            _ => {
                if let Some(c) = letter(name) {
                    out.push_str(&format!("&#{};", c as u32));
                }
            }
        }
        rest = &rest[name_len + 2..];
    }
    out.push_str(rest);
    Cow::Owned(out)
}

fn letter(name: &str) -> Option<char> {
    Some(match name {
        "nbsp" => '\u{a0}',
        "ensp" | "emsp" | "thinsp" => ' ',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201c}',
        "rdquo" => '\u{201d}',
        "sbquo" => '\u{201a}',
        "bdquo" => '\u{201e}',
        "hellip" => '\u{2026}',
        "laquo" => '\u{ab}',
        "raquo" => '\u{bb}',
        "lsaquo" => '\u{2039}',
        "rsaquo" => '\u{203a}',
        "middot" => '\u{b7}',
        "bull" => '\u{2022}',
        "dagger" => '\u{2020}',
        "Dagger" => '\u{2021}',
        "sect" => '\u{a7}',
        "para" => '\u{b6}',
        "copy" => '\u{a9}',
        "deg" => '\u{b0}',
        "prime" => '\u{2032}',
        "Prime" => '\u{2033}',
        "times" => '\u{d7}',
        "divide" => '\u{f7}',
        "frac12" => '\u{bd}',
        "frac14" => '\u{bc}',
        "frac34" => '\u{be}',
        "pound" => '\u{a3}',
        "shy" | "zwnj" | "zwj" => return None,
        "aelig" => '\u{e6}',
        "AElig" => '\u{c6}',
        "oelig" => '\u{153}',
        "OElig" => '\u{152}',
        "szlig" => '\u{df}',
        "ccedil" => '\u{e7}',
        "Ccedil" => '\u{c7}',
        _ => return accented(name),
    })
}

/// "eacute", "Uuml", "agrave" and the like.
fn accented(name: &str) -> Option<char> {
    const BASES: &str = "aeiouyAEIOUYnNcC";
    let (base, mark) = name.split_at(1);
    let base = base.chars().next().filter(|c| BASES.contains(*c))?;
    let mark = match mark {
        "acute" => '\u{301}',
        "grave" => '\u{300}',
        "circ" => '\u{302}',
        "tilde" => '\u{303}',
        "uml" => '\u{308}',
        "ring" => '\u{30a}',
        "cedil" => '\u{327}',
        _ => return None,
    };
    // The letter and its mark, as one where Unicode has one.
    let composed: &[(char, char, char)] = &[
        ('a', '\u{301}', 'á'), ('e', '\u{301}', 'é'), ('i', '\u{301}', 'í'), ('o', '\u{301}', 'ó'), ('u', '\u{301}', 'ú'),
        ('a', '\u{300}', 'à'), ('e', '\u{300}', 'è'), ('i', '\u{300}', 'ì'), ('o', '\u{300}', 'ò'), ('u', '\u{300}', 'ù'),
        ('a', '\u{302}', 'â'), ('e', '\u{302}', 'ê'), ('i', '\u{302}', 'î'), ('o', '\u{302}', 'ô'), ('u', '\u{302}', 'û'),
        ('a', '\u{308}', 'ä'), ('e', '\u{308}', 'ë'), ('i', '\u{308}', 'ï'), ('o', '\u{308}', 'ö'), ('u', '\u{308}', 'ü'),
        ('n', '\u{303}', 'ñ'), ('a', '\u{303}', 'ã'), ('o', '\u{303}', 'õ'), ('a', '\u{30a}', 'å'), ('c', '\u{327}', 'ç'),
        ('E', '\u{301}', 'É'), ('A', '\u{300}', 'À'), ('O', '\u{308}', 'Ö'), ('U', '\u{308}', 'Ü'), ('A', '\u{308}', 'Ä'),
    ];
    composed.iter().find(|(b, m, _)| *b == base && *m == mark).map(|(.., c)| *c)
}

/// The blocks of a chapter, and the places in it that can be linked to.
pub(crate) fn chapter(xhtml: &str) -> Result<(Vec<Block>, HashMap<String, usize>), String> {
    let xhtml = with_numbered_letters(xhtml);
    let doc = crate::xml(&xhtml)?;
    let root = doc.root_element();
    let body = root.children().find(|n| n.has_tag_name_local("body")).unwrap_or(root);
    let mut w = Walker::default();
    w.walk(body, 0);
    w.end_block();
    Ok((w.blocks, w.anchors))
}

trait Local {
    fn has_tag_name_local(&self, name: &str) -> bool;
}

impl Local for Node<'_, '_> {
    fn has_tag_name_local(&self, name: &str) -> bool {
        self.is_element() && self.tag_name().name().eq_ignore_ascii_case(name)
    }
}

#[derive(Default)]
struct Walker {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    heading: Option<u8>,
    quoted: usize,
    italic: usize,
    anchors: HashMap<String, usize>,
}

impl Walker {
    fn walk(&mut self, node: Node<'_, '_>, depth: usize) {
        if depth > DEEPEST {
            return;
        }
        for child in node.children() {
            if child.is_text() {
                self.add(child.text().unwrap_or_default());
                continue;
            }
            if !child.is_element() {
                continue;
            }
            if let Some(id) = child.attribute("id") {
                self.anchors.entry(id.to_owned()).or_insert(self.blocks.len());
            }
            let name = child.tag_name().name().to_ascii_lowercase();
            let kind = child.attribute((OPS, "type")).unwrap_or_default();
            match name.as_str() {
                "script" | "style" | "head" | "title" | "svg" | "math" | "img" | "image" | "audio" | "video" | "object"
                | "iframe" | "rt" | "rp" | "nav" | "template" | "noscript" | "canvas" => {}
                // The numbers of notes, which would only be odd digits in the words.
                "a" | "sup" | "span" if kind.contains("noteref") || kind.contains("pagebreak") => {}
                "br" | "hr" => self.end_block(),
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    self.end_block();
                    let was = self.heading.replace(name.as_bytes()[1] - b'0');
                    self.walk(child, depth + 1);
                    self.end_block();
                    self.heading = was;
                }
                "blockquote" => {
                    self.end_block();
                    self.quoted += 1;
                    self.walk(child, depth + 1);
                    self.end_block();
                    self.quoted -= 1;
                }
                "i" | "em" | "cite" | "var" | "dfn" => {
                    self.italic += 1;
                    self.walk(child, depth + 1);
                    self.italic -= 1;
                }
                "p" | "div" | "li" | "dt" | "dd" | "section" | "article" | "header" | "footer" | "figure" | "figcaption"
                | "aside" | "table" | "tr" | "td" | "th" | "tbody" | "thead" | "tfoot" | "ul" | "ol" | "dl" | "pre"
                | "hgroup" | "main" | "body" | "address" | "center" | "caption" | "html" => {
                    self.end_block();
                    self.walk(child, depth + 1);
                    self.end_block();
                }
                _ => self.walk(child, depth + 1),
            }
        }
    }

    /// Words, with their spaces made single.
    fn add(&mut self, text: &str) {
        let italic = self.italic > 0;
        let mut words = String::with_capacity(text.len());
        let mut space = text.starts_with(is_space) && self.spans.last().is_some_and(|s| !s.text.ends_with(' '));
        for word in text.split(is_space).filter(|w| !w.is_empty()) {
            if space {
                words.push(' ');
            }
            words.push_str(word);
            space = true;
        }
        if text.ends_with(is_space) && !words.is_empty() {
            words.push(' ');
        }
        if words.is_empty() && !space {
            return;
        }
        if words.is_empty() {
            words.push(' ');
        }
        match self.spans.last_mut() {
            Some(last) if last.italic == italic => last.text.push_str(&words),
            _ => self.spans.push(Span { text: words, italic }),
        }
    }

    fn end_block(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        // No space at either end, and none twice where two runs meet.
        for ix in 1..spans.len() {
            if spans[ix - 1].text.ends_with(' ') && spans[ix].text.starts_with(' ') {
                spans[ix].text.remove(0);
            }
        }
        if let Some(first) = spans.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = spans.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
        spans.retain(|s| !s.text.is_empty());
        if spans.is_empty() {
            return;
        }
        let kind = match (self.heading, self.quoted) {
            (Some(level), _) => Kind::Heading(level.clamp(1, 6)),
            (None, 0) => Kind::Paragraph,
            (None, _) => Kind::Quote,
        };
        self.blocks.push(Block { kind, spans });
    }
}

/// The spaces of HTML; a space that does not break stays a letter.
fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

/// All the words under an element, with single spaces.
pub(crate) fn words_of(node: Node<'_, '_>) -> String {
    let all: String = node.descendants().filter(Node::is_text).filter_map(|n| n.text()).collect();
    all.split(is_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_named_as_in_html_become_numbers() {
        assert_eq!(with_numbered_letters("a&nbsp;b &amp; c&mdash;d &eacute;t&eacute; &zork; &#160; & x"), "a&#160;b &amp; c&#8212;d &#233;t&#233;  &#160; & x");
    }

    #[test]
    fn a_chapter_is_headings_paragraphs_and_quotations() {
        let xhtml = r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
            <head><title>x</title><style>p { color: red }</style></head>
            <body><section id="s1"><h2>BOOK   VII</h2>
            <p>And now, <i>I said</i>, let me show<a epub:type="noteref" href="n.xhtml#1">1</a> in a figure.</p>
            <blockquote><p>Behold! human beings</p><p>living in a den</p></blockquote>
            <p><img src="a.png" alt="cave"/></p><p id="two">Line one<br/>line two</p></section></body></html>"#;
        let (blocks, anchors) = chapter(xhtml).expect("it is read");
        let texts: Vec<(Kind, String)> = blocks.iter().map(|b| (b.kind, b.text())).collect();
        assert_eq!(
            texts,
            [
                (Kind::Heading(2), "BOOK VII".to_owned()),
                (Kind::Paragraph, "And now, I said, let me show in a figure.".to_owned()),
                (Kind::Quote, "Behold! human beings".to_owned()),
                (Kind::Quote, "living in a den".to_owned()),
                (Kind::Paragraph, "Line one".to_owned()),
                (Kind::Paragraph, "line two".to_owned()),
            ]
        );
        assert_eq!(blocks[1].spans[1], Span { text: "I said".into(), italic: true });
        assert_eq!((anchors["s1"], anchors["two"]), (0, 4));
    }
}
