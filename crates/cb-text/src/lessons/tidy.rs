//! The few kinds of Markdown lessons may have: paragraphs, emphasis, lists and quotations. Everything else becomes plain
//! text or is left out with a remark, so that a file from somewhere else can only ever show words.

use std::iter::Peekable;

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

/// How deep lists and quotations are kept in each other.
const MOST_DEEP: usize = 6;

/// What was not taken over as it stood, with the line counted from the first one of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Left {
    Picture(u32),
    Html(u32),
}

/// A paragraph, an item of a list or a quotation, as plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Block {
    pub text: String,
    /// The line it begins in, counted from the first one of the text.
    pub line: u32,
    pub item: bool,
    /// It was marked as a quotation.
    pub quoted: bool,
}

type Events<'a> = Vec<(Event<'a>, u32)>;

fn events<'a>(raw: &'a str, left: &mut Vec<Left>) -> Events<'a> {
    let (mut line, mut seen) = (0u32, 0usize);
    let mut out = Vec::new();
    let mut in_picture = 0usize;
    for (event, range) in Parser::new_ext(raw, Options::empty()).into_offset_iter() {
        if range.start > seen {
            line += u32::try_from(raw[seen..range.start].matches('\n').count()).unwrap_or(0);
            seen = range.start;
        }
        match event {
            Event::Start(Tag::Image { .. }) => {
                in_picture += 1;
                left.push(Left::Picture(line));
            }
            Event::End(TagEnd::Image) => in_picture = in_picture.saturating_sub(1),
            _ if in_picture > 0 => {}
            Event::Html(html) | Event::InlineHtml(html) => {
                let tag = html.trim();
                if is_break(tag) {
                    out.push((Event::HardBreak, line));
                } else if !tag.is_empty() && !(tag.starts_with("<!--") && tag.ends_with("-->")) {
                    left.push(Left::Html(line));
                    out.push((Event::Text(tag.to_owned().into()), line));
                }
            }
            event => out.push((event, line)),
        }
    }
    out
}

fn is_break(tag: &str) -> bool {
    matches!(tag.to_ascii_lowercase().replace(' ', "").as_str(), "<br>" | "<br/>" | "</br>")
}

/// `raw` with only the Markdown lessons may have.
pub(super) fn tidy(raw: &str, left: &mut Vec<Left>) -> String {
    render(&mut events(raw, left).into_iter().peekable(), 0).join("\n\n")
}

/// The blocks up to the end of the list item or quotation that is being read.
fn render<'a>(events: &mut Peekable<impl Iterator<Item = (Event<'a>, u32)>>, deep: usize) -> Vec<String> {
    let mut blocks: Vec<String> = Vec::new();
    let mut cur = String::new();
    // Lists and quotations that go too deep are read as if they weren't there.
    let mut flat = 0usize;
    while let Some((event, _)) = events.next() {
        match event {
            Event::Start(Tag::BlockQuote(_)) if deep < MOST_DEEP => {
                finish(&mut cur, &mut blocks);
                let inner = render(events, deep + 1).join("\n\n");
                if !inner.is_empty() {
                    blocks.push(prefixed(&inner, "> ", "> "));
                }
            }
            Event::Start(Tag::List(first)) if deep < MOST_DEEP => {
                finish(&mut cur, &mut blocks);
                let mut number = first;
                let mut items = Vec::new();
                while let Some((Event::Start(Tag::Item), _)) = events.peek() {
                    events.next();
                    let inner = render(events, deep + 1).join("\n\n");
                    let marker = match &mut number {
                        Some(n) => {
                            *n += 1;
                            format!("{}. ", *n - 1)
                        }
                        None => "- ".to_owned(),
                    };
                    if !inner.is_empty() {
                        items.push(prefixed(&inner, &marker, &" ".repeat(marker.len())));
                    }
                }
                events.next();
                if !items.is_empty() {
                    blocks.push(items.join("\n"));
                }
            }
            Event::Start(Tag::BlockQuote(_) | Tag::List(_) | Tag::Item) => {
                finish(&mut cur, &mut blocks);
                flat += 1;
            }
            Event::End(TagEnd::BlockQuote(_) | TagEnd::List(_) | TagEnd::Item) => {
                finish(&mut cur, &mut blocks);
                if flat == 0 {
                    break;
                }
                flat -= 1;
            }
            Event::Start(Tag::Paragraph | Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::HtmlBlock)
            | Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::CodeBlock | TagEnd::HtmlBlock) => {
                finish(&mut cur, &mut blocks);
            }
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) => cur.push('*'),
            Event::Start(Tag::Strong) | Event::End(TagEnd::Strong) => cur.push_str("**"),
            Event::Text(t) | Event::Code(t) => escape(&t, &mut cur),
            Event::SoftBreak => cur.push('\n'),
            Event::HardBreak => cur.push_str("  \n"),
            _ => {}
        }
    }
    finish(&mut cur, &mut blocks);
    blocks
}

fn prefixed(text: &str, first: &str, rest: &str) -> String {
    let lines = text.lines().enumerate().map(|(i, l)| format!("{}{l}", if i == 0 { first } else { rest }).trim_end().to_owned());
    lines.collect::<Vec<_>>().join("\n")
}

/// Ends a paragraph. What would begin a list or a heading there only because a line broke at it stays text.
fn finish(cur: &mut String, blocks: &mut Vec<String>) {
    let text = std::mem::take(cur);
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let guarded = text.lines().map(|l| {
        let digits = l.bytes().take_while(u8::is_ascii_digit).count();
        let mark = &l[digits..];
        if digits > 0 && (mark.starts_with(". ") || mark.starts_with(") ")) {
            format!("{}\\{mark}", &l[..digits])
        } else if l.starts_with(['#', '>', '=', '~']) || ["- ", "+ ", "--", "-\t"].iter().any(|m| l.starts_with(m)) || l == "-" || l == "+" {
            format!("\\{l}")
        } else {
            l.to_owned()
        }
    });
    blocks.push(guarded.collect::<Vec<_>>().join("\n"));
}

/// Plain text as Markdown.
pub(super) fn escape(text: &str, out: &mut String) {
    let mut before = out.chars().next_back();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        let inside = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let special = match c {
            '\\' | '*' | '`' | '[' => true,
            '_' => !(inside(before) && inside(next)),
            '<' | '&' => next.is_none_or(|n| !n.is_whitespace()),
            _ => false,
        };
        if special {
            out.push('\\');
        }
        out.push(c);
        before = Some(c);
    }
}

/// The paragraphs, items and quotations of `raw`, each as plain text.
pub(super) fn blocks(raw: &str, left: &mut Vec<Left>) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut cur: Option<Block> = None;
    let mut deep = 0usize;
    fn close(cur: &mut Option<Block>, out: &mut Vec<Block>) {
        if let Some(mut b) = cur.take() {
            b.text = b.text.lines().map(str::trim).collect::<Vec<_>>().join("\n").trim().to_owned();
            if !b.text.is_empty() {
                out.push(b);
            }
        }
    }
    let begin = |line: u32, item: bool, quoted: bool| Some(Block { text: String::new(), line, item, quoted });
    for (event, line) in events(raw, left) {
        match event {
            // The items of the outermost list are the blocks, not the list.
            Event::Start(Tag::List(_)) if deep == 0 => {}
            Event::End(TagEnd::List(_)) if deep == 0 => {}
            Event::Start(tag) if is_block(&tag) => {
                if deep == 0 {
                    close(&mut cur, &mut out);
                    cur = begin(line, tag == Tag::Item, matches!(tag, Tag::BlockQuote(_)));
                } else if let Some(b) = &mut cur {
                    let text = b.text.trim_end().len();
                    b.text.truncate(text);
                    if !b.text.is_empty() {
                        b.text.push_str(match (b.text.ends_with([':', '.', '?', '!', ';', ',']), b.quoted) {
                            (_, true) => "\n",
                            (true, false) => " ",
                            (false, false) => "; ",
                        });
                    }
                }
                deep += 1;
            }
            Event::End(tag) if is_block_end(tag) => {
                deep = deep.saturating_sub(1);
                if deep == 0 {
                    close(&mut cur, &mut out);
                }
            }
            Event::Text(t) | Event::Code(t) => cur.get_or_insert_with(|| Block { text: String::new(), line, item: false, quoted: false }).text.push_str(&t),
            Event::SoftBreak => {
                if let Some(b) = &mut cur {
                    b.text.push(' ');
                }
            }
            Event::HardBreak => {
                if let Some(b) = &mut cur {
                    b.text.push('\n');
                }
            }
            _ => {}
        }
    }
    close(&mut cur, &mut out);
    out
}

fn is_block(tag: &Tag<'_>) -> bool {
    matches!(
        tag,
        Tag::Paragraph | Tag::Heading { .. } | Tag::CodeBlock(_) | Tag::HtmlBlock | Tag::BlockQuote(_) | Tag::List(_) | Tag::Item
    )
}

fn is_block_end(tag: TagEnd) -> bool {
    matches!(
        tag,
        TagEnd::Paragraph
            | TagEnd::Heading(_)
            | TagEnd::CodeBlock
            | TagEnd::HtmlBlock
            | TagEnd::BlockQuote(_)
            | TagEnd::List(_)
            | TagEnd::Item
    )
}

/// All of `raw` as plain text, its blocks on lines of their own.
pub(super) fn plain(raw: &str, left: &mut Vec<Left>) -> String {
    blocks(raw, left).into_iter().map(|b| b.text).collect::<Vec<_>>().join("\n")
}
