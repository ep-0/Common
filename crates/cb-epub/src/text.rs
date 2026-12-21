//! The words of a chapter: its XHTML taken apart into headings, paragraphs and paragraphs of block quotations, with
//! the italics kept. Everything else (pictures, scripts, styles, note numbers) is left out.

use std::borrow::Cow;
use std::collections::HashMap;

use roxmltree::Node;

use crate::{Block, Kind, Span};

/// Elements deeper than this are left out: a hostile book could nest them until the stack runs out.
const DEEPEST: usize = 200;
/// Letters that are not seen and would only be in the way in a quotation or a search: the zero-width no-break space
/// (books have thousands of them, before dashes), the word joiner, the zero-width space and the soft hyphen. A space
/// that does not break is kept.
const UNSEEN: [char; 4] = ['\u{feff}', '\u{2060}', '\u{200b}', '\u{ad}'];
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

/// A part made ready to be read as XML: without its document type, and with HTML's names for letters as numbers.
pub(crate) fn readable(text: &str) -> Cow<'_, str> {
    match without_document_type(text) {
        Cow::Borrowed(text) => with_numbered_letters(text),
        Cow::Owned(text) => Cow::Owned(with_numbered_letters(&text).into_owned()),
    }
}

/// The part without its `<!DOCTYPE …>`. The names it declares can each stand for others (`<!ENTITY b "&a;&a;&a;">`), so
/// that a few kilobytes stand for gigabytes of text; and nothing in a book needs them, as HTML's names for letters are
/// put as numbers here. What is not understood is left as it is, and the XML reader then says the part is broken.
fn without_document_type(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let found = |from: usize, what: &[u8]| bytes[from..].windows(what.len()).position(|w| w == what).map(|at| from + at + what.len());
    // Before it there can only be spaces, the XML declaration and other instructions, and comments.
    let mut at = 0;
    loop {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let next = match &bytes[at..] {
            [b'<', b'?', ..] => found(at, b"?>"),
            [b'<', b'!', b'-', b'-', ..] => found(at + 4, b"-->"),
            _ => break,
        };
        let Some(next) = next else { return Cow::Borrowed(text) };
        at = next;
    }
    if !bytes.get(at..at + 9).is_some_and(|b| b.eq_ignore_ascii_case(b"<!DOCTYPE")) {
        return Cow::Borrowed(text);
    }
    // Its end is the first '>' that is not in quotes, a comment, an instruction, or the brackets of its declarations.
    let mut ix = at + 9;
    let mut declarations = false;
    while ix < bytes.len() {
        let next = match bytes[ix] {
            quote @ (b'"' | b'\'') => found(ix + 1, &[quote]),
            b'<' if bytes[ix..].starts_with(b"<!--") => found(ix + 4, b"-->"),
            b'<' if bytes[ix..].starts_with(b"<?") => found(ix + 2, b"?>"),
            b'[' => {
                declarations = true;
                Some(ix + 1)
            }
            b']' => {
                declarations = false;
                Some(ix + 1)
            }
            b'>' if !declarations => {
                return Cow::Owned(format!("{}{}", &text[..at], &text[ix + 1..]));
            }
            _ => Some(ix + 1),
        };
        let Some(next) = next else { break };
        ix = next;
    }
    Cow::Borrowed(text)
}

/// HTML's names for letters, which XML does not know, as numbers. A name not known here is taken out, whatever letters
/// it is made of and however long it is, so that the XML reader never meets a name it does not know.
pub(crate) fn with_numbered_letters(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return Cow::Borrowed(text);
    }
    // The letters of XML's names, and some more.
    let in_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':') || !c.is_ascii();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let name_len = rest[1..].find(|c: char| !in_name(c)).unwrap_or(rest.len() - 1);
        let named = name_len > 0 && rest[1 + name_len..].starts_with(';');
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
    let base = name.chars().next().filter(|c| BASES.contains(*c))?;
    let mark = &name[base.len_utf8()..];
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
    let xhtml = readable(xhtml);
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

    /// Words, with their spaces made single and the letters that are not seen left out.
    fn add(&mut self, text: &str) {
        // Each is looked for by itself, as that is quicker than looking at every letter; none is in plain ASCII.
        let mut seen = Cow::Borrowed(text);
        for unseen in UNSEEN {
            if !seen.is_ascii() && seen.contains(unseen) {
                seen = Cow::Owned(seen.replace(unseen, ""));
            }
        }
        let text = seen.as_ref();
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

/// All the words under an element, with single spaces: a title, an author, a line of the contents. Those are short, so
/// no more than the first thousand nodes under it and two hundred bytes of words are taken, and the lines of the
/// contents in it (lists, list items, the points of `toc.ncx`) are left out, as they are lines of their own. Else lines
/// put one inside another, as a hostile book could, would each take the words of those inside them: a book of a few
/// kilobytes could make hundreds of megabytes of names.
pub(crate) fn words_of(node: Node<'_, '_>) -> String {
    words_within(node, 200)
}

/// The same for a title or an author, which can be longer than a line of the contents: up to a thousand bytes.
pub(crate) fn title_of(node: Node<'_, '_>) -> String {
    words_within(node, 1_000)
}

/// The words under an element, as `words_of` takes them, up to so many bytes. Words cut short end at a word, with "…".
fn words_within(node: Node<'_, '_>, most: usize) -> String {
    const MOST_NODES: usize = 1_000;
    let a_line = |n: &Node<'_, '_>| n.is_element() && ["ol", "ul", "li", "navPoint"].iter().any(|l| n.tag_name().name().eq_ignore_ascii_case(l));
    let mut all = String::new();
    let (mut next, mut nodes) = (node.first_child(), 0);
    while let Some(at) = next {
        nodes += 1;
        if nodes > MOST_NODES || all.len() > most {
            break;
        }
        for c in at.text().filter(|_| at.is_text()).unwrap_or_default().chars() {
            match c {
                c if UNSEEN.contains(&c) => {}
                c if is_space(c) => {
                    if !all.is_empty() && !all.ends_with(' ') {
                        all.push(' ');
                    }
                }
                c => all.push(c),
            }
            if all.len() > most {
                break;
            }
        }
        // The next node in the order of the text: the first inside this one, unless it is a line; else the next
        // after it, or after the nearest element around it, within the element.
        next = at.first_child().filter(|_| !a_line(&at)).or_else(|| {
            let mut from = at;
            loop {
                if let Some(after) = from.next_sibling() {
                    return Some(after);
                }
                from = from.parent().filter(|p| p.id() != node.id())?;
            }
        });
    }
    // There were more words than room for them.
    if all.len() > most {
        let room = most - '\u{2026}'.len_utf8();
        while all.len() > room {
            all.pop();
        }
        if let Some(space) = all.rfind(' ').filter(|s| *s > room / 2) {
            all.truncate(space);
        }
        let mut cut = all.trim_end().to_owned();
        cut.push('\u{2026}');
        return cut;
    }
    all.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_named_as_in_html_become_numbers() {
        assert_eq!(with_numbered_letters("a&nbsp;b &amp; c&mdash;d &eacute;t&eacute; &zork; &#160; & x"), "a&#160;b &amp; c&#8212;d &#233;t&#233;  &#160; & x");
        // Names HTML does not have are taken out, whatever they are made of.
        let long = "a".repeat(40);
        assert_eq!(with_numbered_letters(&format!("1&a_b;2&x-y.z;3&{long};4&\u{e9}t\u{e9};5&ns:n;6")), "123456");
    }

    #[test]
    fn the_document_type_and_what_it_declares_are_taken_out() {
        let declared = "<?xml version=\"1.0\"?>\n<!-- made > here -->\n<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML 1.1//EN\" \"x>y.dtd\" [\n\
            <!ENTITY a_b \"]>&quot;'\">\n<!-- ]> -->\n<!ENTITY c.d '&a_b;&a_b;'>\n]>\n<html><p>&c.d;&nbsp;</p></html>";
        assert_eq!(readable(declared), "<?xml version=\"1.0\"?>\n<!-- made > here -->\n\n<html><p>&#160;</p></html>");
        let ready = readable(declared);
        let doc = crate::xml(&ready).expect("it is read");
        assert_eq!(doc.root_element().first_child().and_then(|p| p.text()), Some("\u{a0}"));
        // A document type without declarations, as most books have.
        assert_eq!(readable("<!DOCTYPE html>\n<html/>"), "\n<html/>");
        // One that does not end is left for the XML reader, which will not read it.
        let unended = "<!DOCTYPE html [<!ENTITY a \"x\">";
        assert_eq!(readable(unended), unended);
        assert!(crate::xml(declared).is_err(), "a document type is never read");
        assert!(crate::xml("<html><p>&zork;</p></html>").is_err(), "and a name left is an error, never text");
    }

    #[test]
    fn a_line_inside_others_is_only_a_line() {
        let deep = 5_000;
        let mut xml = String::new();
        for ix in 0..deep {
            xml.push_str(&format!("<a>Line {ix} "));
        }
        xml.push_str(&"</a>".repeat(deep));
        let doc = crate::xml(&xml).expect("it is read");
        let words = words_of(doc.root_element());
        assert!(words.starts_with("Line 0 Line 1 Line 2 "), "{words}");
        assert!(words.len() <= 200, "{}", words.len());
        // A name of many words is cut short, between letters.
        let xml = format!("<a>  {}</a>", "\u{e9}t\u{e9} ".repeat(5_000));
        let doc = crate::xml(&xml).expect("it is read");
        let words = words_of(doc.root_element());
        assert!(words.len() <= 200 && words.len() > 190, "{}", words.len());
        assert!(words.starts_with("\u{e9}t\u{e9} \u{e9}t\u{e9}"), "{words}");
        assert!(words.ends_with("\u{e9}t\u{e9}\u{2026}"), "at the end of a word, and said to be cut: {words}");
        // A title has more room; a name that fits is not cut.
        let title = format!("<a>{}</a>", "word ".repeat(150));
        let doc = crate::xml(&title).expect("it is read");
        assert_eq!(title_of(doc.root_element()), "word ".repeat(150).trim_end());
        assert_eq!(words_of(doc.root_element()).chars().last(), Some('\u{2026}'));
        // Lines of the contents inside a line are not part of its name, and letters that are not seen are left out.
        let xml = "<li><a href=\"c.xhtml\">Book\u{2060} <i>VII</i>\u{feff} <ol><li><a>Book VIII</a></li></ol></a></li>";
        let doc = crate::xml(xml).expect("it is read");
        let link = doc.root_element().first_child().expect("the link");
        assert_eq!(words_of(link), "Book VII");
        let ncx = "<navLabel><text>Book VII</text><navPoint><navLabel><text>Book VIII</text></navLabel></navPoint> </navLabel>";
        let doc = crate::xml(ncx).expect("it is read");
        assert_eq!(words_of(doc.root_element()), "Book VII");
    }

    #[test]
    fn letters_that_are_not_seen_are_left_out() {
        let xhtml = "<html><body><p>enlightened or unenlightened:\u{feff}\u{2014}Behold! un\u{ad}der\u{200b}ground \u{2060}den\u{a0}here</p>\
            <p>\u{feff}</p><p>a <i>\u{feff}</i> b</p></body></html>";
        let (blocks, _) = chapter(xhtml).expect("it is read");
        let texts: Vec<String> = blocks.iter().map(Block::text).collect();
        assert_eq!(texts, ["enlightened or unenlightened:\u{2014}Behold! underground den\u{a0}here", "a b"]);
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
