//! Markdown to DOCX (docx-rs), for [`crate::export::docx`].
//!
//! The Markdown is read with pulldown-cmark (tables, footnotes, strikethrough, task lists; front matter is cut off
//! first by [`crate::front_matter`]) and written with named Word styles, so the document can be restyled in Word:
//! "Heading 1".."Heading 6", "Quote", "Premise", "Source Code", "Footnote Text", "Bibliography", and the character styles
//! "Hyperlink", "Verbatim Char" and "Footnote Reference".

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::Cursor;

use docx_rs::{
    AbstractNumbering, AlignmentType, BreakType, Docx, FieldCharType, Footnote, Hyperlink, HyperlinkType,
    IndentLevel, InstrText, Level, LevelJc, LevelOverride, LevelText, LineSpacing, NumberFormat, Numbering,
    NumberingId, Paragraph, ParagraphChild, Run, RunFonts, SpecialIndentType, Start, Style,
    PageMargin, StyleType, Table, TableCell, TableRow, VertAlignType,
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::error::ExportError;
use crate::export::AFTER_NUMBER;
use crate::front_matter;
use crate::paper;
use crate::rich::{self, Rich, Span};

/// The bibliography appended after the text.
pub(crate) struct References {
    pub(crate) heading: &'static str,
    pub(crate) entries: Vec<Rich>,
}

/// One indentation step (half an inch), in twentieths of a point.
const INDENT: i32 = 720;
/// An inch of margin all round, in twentieths of a point.
const MARGIN: i32 = 1440;
/// Abstract numbering ids; docx-rs reserves 1 (and numbering instance 1) for its default list.
const BULLET_ABSTRACT: usize = 2;
const DECIMAL_ABSTRACT: usize = 3;
const FIRST_NUMBERING: usize = 2;
/// Word supports nine list levels.
const MAX_LIST_LEVEL: usize = 8;

const BODY_FONT: &str = "Georgia";
const CODE_FONT: &str = "Consolas";

/// The DOCX bytes of `md`, followed by `references`.
pub(crate) fn build(md: &str, references: Option<References>) -> Result<Vec<u8>, ExportError> {
    let (blocks, numberings) = convert(md, references);
    let mut doc = base_document();
    for ListDef {
        id,
        abstract_id,
        level,
        start,
    } in numberings
    {
        let mut numbering = Numbering::new(id, abstract_id);
        if let Some(start) = start {
            // Lists sharing a definition continue one count in Word unless each one restarts it.
            numbering = numbering.add_override(LevelOverride::new(level).start(start));
        }
        doc = doc.add_numbering(numbering);
    }
    for block in blocks {
        doc = match block {
            Block::Paragraph(p) => doc.add_paragraph(*p),
            Block::Table(t) => doc.add_table(*t),
        };
    }
    let mut out = Cursor::new(Vec::new());
    let mut parts = doc.build();
    parts.footnotes = with_live_numbers(parts.footnotes);
    parts
        .pack(&mut out)
        .map_err(|e| ExportError::Docx(e.to_string()))?;
    Ok(out.into_inner())
}

/// The notes with Word's own mark in place of each written number, so that the numbers stay right when a note is added
/// in Word. docx-rs cannot write the mark.
fn with_live_numbers(part: Vec<u8>) -> Vec<u8> {
    let xml = match String::from_utf8(part) {
        Ok(xml) => xml,
        Err(e) => return e.into_bytes(),
    };
    let mut out = String::with_capacity(xml.len());
    for (n, note) in xml.split("<w:footnote ").enumerate() {
        if n > 0 {
            out.push_str("<w:footnote ");
        }
        let id = note.strip_prefix("w:id=\"").and_then(|r| r.split_once('"')).map(|(id, _)| id);
        let written = id.map(|id| format!("<w:t xml:space=\"preserve\">{id}\u{a0}</w:t>"));
        match written.filter(|w| note.contains(w.as_str())) {
            Some(w) => {
                let live = "<w:footnoteRef /><w:t xml:space=\"preserve\">\u{a0}</w:t>";
                out.push_str(&note.replacen(&w, live, 1));
            }
            None => out.push_str(note),
        }
    }
    out.into_bytes()
}

/// The paragraphs and tables of `md` (after its front matter) and `references`, and the lists they number.
fn convert(md: &str, references: Option<References>) -> (Vec<Block>, Vec<ListDef>) {
    let (body, notes) = split_footnotes(front_matter::body(md));
    let mut footnotes = HashMap::new();
    let none = HashMap::new();
    for (label, events) in notes {
        let mut conv = Converter::new(Some(NOTE_STYLE), &none);
        conv.run(events);
        let (blocks, numberings) = conv.finish();
        if !numberings.is_empty() {
            tracing::debug!("lists inside a footnote are exported as indented paragraphs");
        }
        let paragraphs: Vec<Paragraph> = blocks
            .into_iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(*p),
                Block::Table(_) => {
                    tracing::debug!("a table inside a footnote is left out of the DOCX");
                    None
                }
            })
            .collect();
        footnotes.entry(footnote_key(&label)).or_insert(paragraphs);
    }

    let mut conv = Converter::new(None, &footnotes);
    conv.titled = opens_with_its_title(&body);
    let sections = if conv.titled { 1 } else { 2 };
    conv.run(body);
    let (mut blocks, numberings) = conv.finish();

    if let Some(refs) = references.filter(|r| !r.entries.is_empty()) {
        blocks.push(Block::Paragraph(Box::new(
            Paragraph::new()
                .style(HEADING_STYLES[sections - 1])
                .add_run(Run::new().add_text(clean(refs.heading))),
        )));
        for entry in &refs.entries {
            blocks.push(Block::Paragraph(Box::new(rich_paragraph(
                entry,
                "Bibliography",
            ))));
        }
    }
    (blocks, numberings)
}

/// The text starts with a top heading and has no other: that heading is the essay's title, as it is in the editor, and
/// the sections below it start at "Heading 1".
fn opens_with_its_title(body: &Events<'_>) -> bool {
    let top = |e: &&Event<'_>| matches!(e, Event::Start(Tag::Heading { level: HeadingLevel::H1, .. }));
    body.first().as_ref().is_some_and(top) && body.iter().filter(top).count() == 1
}

/// The Markdown dialect of the essay. No metadata blocks: pulldown-cmark finds them at any block start, so a `---`
/// section break followed by text would hide everything up to the next `---` or `...` line (front matter is cut off
/// before parsing instead).
fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
}

/// The key a footnote label is matched by. Labels match without regard to case, as in pulldown-cmark (which only
/// reports a reference whose definition it found that way) and in GFM, which the HTML export follows. Lowercasing,
/// uppercasing and lowercasing again folds the cases plain lowercasing misses (`ß`/`ẞ`/`SS`, final sigma).
fn footnote_key(label: &str) -> String {
    label.to_lowercase().to_uppercase().to_lowercase()
}

type Events<'a> = Vec<Event<'a>>;

/// The body events and the events of each footnote definition (by label).
fn split_footnotes(md: &str) -> (Events<'_>, Vec<(String, Events<'_>)>) {
    let mut body = Vec::new();
    let mut notes: Vec<(String, Events<'_>)> = Vec::new();
    let mut current: Option<(String, Events<'_>)> = None;
    let mut depth = 0usize;
    for event in Parser::new_ext(md, options()) {
        match (&event, current.as_mut()) {
            (Event::Start(Tag::FootnoteDefinition(label)), None) => {
                current = Some((label.to_string(), Vec::new()));
                depth = 0;
            }
            (Event::Start(_), Some((_, events))) => {
                depth += 1;
                events.push(event);
            }
            (Event::End(TagEnd::FootnoteDefinition), Some(_)) if depth == 0 => {
                if let Some(done) = current.take() {
                    notes.push(done);
                }
            }
            (Event::End(_), Some((_, events))) => {
                depth = depth.saturating_sub(1);
                events.push(event);
            }
            (_, Some((_, events))) => events.push(event),
            (_, None) => body.push(event),
        }
    }
    (body, notes)
}

/// The document with its styles, fonts and list definitions.
fn base_document() -> Docx {
    let fonts = |name: &str| {
        RunFonts::new()
            .ascii(name)
            .hi_ansi(name)
            .east_asia(name)
            .cs(name)
    };
    let (width, height) = paper::usual().twips();
    let margins = PageMargin {
        top: MARGIN,
        left: MARGIN,
        bottom: MARGIN,
        right: MARGIN,
        ..PageMargin::new()
    };
    let mut doc = Docx::new()
        .page_size(width, height)
        .page_margin(margins)
        .default_fonts(fonts(BODY_FONT))
        .default_size(24)
        .default_line_spacing(LineSpacing::new().after(160).line(276))
        .add_style(
            Style::new("Title", StyleType::Paragraph)
                .name("Title")
                .based_on("Normal")
                .next("Normal")
                .bold()
                .size(44)
                .line_spacing(LineSpacing::new().after(360).line(264)),
        );
    let heading_sizes = [36, 30, 26, 24, 24, 24];
    for (i, size) in heading_sizes.into_iter().enumerate() {
        let n = i + 1;
        let mut style = Style::new(format!("Heading{n}"), StyleType::Paragraph)
            .name(format!("heading {n}"))
            .based_on("Normal")
            .next("Normal")
            .bold()
            .size(size)
            .line_spacing(
                LineSpacing::new()
                    .before(if n == 1 { 360 } else { 240 })
                    .after(120),
            )
            .outline_lvl(i);
        if n >= 5 {
            style = style.italic();
        }
        doc = doc.add_style(style);
    }
    let mut footnote_ref =
        Style::new("FootnoteReference", StyleType::Character).name("footnote reference");
    footnote_ref.run_property = footnote_ref
        .run_property
        .vert_align(VertAlignType::SuperScript);
    doc = doc
        .add_style(
            Style::new("Quote", StyleType::Paragraph)
                .name("Quote")
                .based_on("Normal")
                .next("Normal")
                .indent(Some(INDENT), None, Some(INDENT), None),
        )
        .add_style(
            Style::new("Premise", StyleType::Paragraph)
                .name("Premise")
                .based_on("Normal")
                .indent(
                    Some(INDENT),
                    Some(SpecialIndentType::Hanging(INDENT)),
                    None,
                    None,
                ),
        )
        .add_style(
            Style::new("SourceCode", StyleType::Paragraph)
                .name("Source Code")
                .based_on("Normal")
                .fonts(fonts(CODE_FONT))
                .size(20)
                .line_spacing(LineSpacing::new().after(160).line(240))
                .indent(Some(INDENT / 2), None, None, None),
        )
        .add_style(
            Style::new("VerbatimChar", StyleType::Character)
                .name("Verbatim Char")
                .fonts(fonts(CODE_FONT))
                .size(20),
        )
        .add_style(
            Style::new("Hyperlink", StyleType::Character)
                .name("Hyperlink")
                .color("0563C1")
                .underline("single"),
        )
        .add_style(
            Style::new("FootnoteText", StyleType::Paragraph)
                .name("footnote text")
                .based_on("Normal")
                .size(20)
                .line_spacing(LineSpacing::new().after(60).line(240)),
        )
        .add_style(footnote_ref)
        .add_style(
            Style::new("Bibliography", StyleType::Paragraph)
                .name("Bibliography")
                .based_on("Normal")
                .indent(
                    Some(INDENT),
                    Some(SpecialIndentType::Hanging(INDENT)),
                    None,
                    None,
                ),
        );
    let mut bullets = AbstractNumbering::new(BULLET_ABSTRACT);
    let mut decimals = AbstractNumbering::new(DECIMAL_ABSTRACT);
    for level in 0..=MAX_LIST_LEVEL {
        let left = Some(INDENT * (level as i32 + 1));
        let hanging = Some(SpecialIndentType::Hanging(INDENT / 2));
        let bullet = ["\u{2022}", "\u{25E6}", "\u{25AA}"][level % 3];
        bullets = bullets.add_level(
            Level::new(
                level,
                Start::new(1),
                NumberFormat::new("bullet"),
                LevelText::new(bullet),
                LevelJc::new("left"),
            )
            .indent(left, hanging, None, None),
        );
        let format = ["decimal", "lowerLetter", "lowerRoman"][level % 3];
        decimals = decimals.add_level(
            Level::new(
                level,
                Start::new(1),
                NumberFormat::new(format),
                LevelText::new(format!("%{}.", level + 1)),
                LevelJc::new("left"),
            )
            .indent(left, hanging, None, None),
        );
    }
    doc.add_abstract_numbering(bullets)
        .add_abstract_numbering(decimals)
}

/// A paragraph of styled text (bibliography entries).
fn rich_paragraph(text: &Rich, style: &str) -> Paragraph {
    let mut p = Paragraph::new().style(style);
    for span in text.spans() {
        p = match span {
            Span::Text(t) | Span::Markdown(t) => p.add_run(Run::new().add_text(clean(t))),
            Span::Italic(t) => p.add_run(Run::new().add_text(clean(t)).italic()),
            Span::Link { text, url } if rich::is_web_url(url) => p.add_hyperlink(
                Hyperlink::new(clean(url), HyperlinkType::External)
                    .add_run(Run::new().add_text(clean(text)).style("Hyperlink")),
            ),
            Span::Link { text, .. } => p.add_run(Run::new().add_text(clean(text))),
        };
    }
    p
}

/// `s` without the characters XML 1.0 cannot hold (C0 controls other than tab and newlines, U+FFFE, U+FFFF).
fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            matches!(c, '\t' | '\n' | '\r') || !(c < ' ' || c == '\u{FFFE}' || c == '\u{FFFF}')
        })
        .collect()
}

enum Block {
    Paragraph(Box<Paragraph>),
    Table(Box<Table>),
}

enum Inline {
    Run(Box<Run>),
    Link(Box<Hyperlink>),
}

/// The paragraph being written.
#[derive(Default)]
struct Para {
    style: Option<&'static str>,
    numbering: Option<(usize, usize)>,
    indent_left: Option<i32>,
    center: bool,
    children: Vec<Inline>,
    /// An open external link: its address and runs.
    link: Option<(String, Vec<Run>)>,
    /// In a footnote. Word looks for the address of a link in the notes' own list, which docx-rs does not write, so the
    /// address is in the text as a field.
    in_note: bool,
}

impl Para {
    fn push(&mut self, run: Run) {
        match &mut self.link {
            Some((_, runs)) => runs.push(run),
            None => self.children.push(Inline::Run(Box::new(run))),
        }
    }

    fn close_link(&mut self) {
        if let Some((url, runs)) = self.link.take() {
            if self.in_note {
                let field = |run: Run| Inline::Run(Box::new(run));
                // Written as it is: the library escapes the text of a run, but not this.
                let address = url.replace('"', "%22").replace('\\', "%5C").replace('&', "&amp;").replace('<', "%3C").replace('>', "%3E");
                let code = InstrText::Unsupported(format!("HYPERLINK \"{address}\""));
                self.children.push(field(Run::new().add_field_char(FieldCharType::Begin, false)));
                self.children.push(field(Run::new().add_instr_text(code)));
                self.children.push(field(Run::new().add_field_char(FieldCharType::Separate, false)));
                self.children.extend(runs.into_iter().map(field));
                self.children.push(field(Run::new().add_field_char(FieldCharType::End, false)));
                return;
            }
            let mut link = Hyperlink::new(url, HyperlinkType::External);
            for run in runs {
                link = link.add_run(run);
            }
            self.children.push(Inline::Link(Box::new(link)));
        }
    }

    fn build(mut self) -> Paragraph {
        self.close_link();
        let mut p = Paragraph::new();
        if let Some(style) = self.style {
            p = p.style(style);
        }
        if let Some((id, level)) = self.numbering {
            p = p.numbering(NumberingId::new(id), IndentLevel::new(level));
        }
        if let Some(left) = self.indent_left {
            p = p.indent(Some(left), None, None, None);
        }
        if self.center {
            p = p.align(AlignmentType::Center);
        }
        for child in self.children {
            p = match child {
                Inline::Run(r) => p.add_run(*r),
                Inline::Link(l) => p.add_hyperlink(*l),
            };
        }
        p
    }
}

/// One list: a numbering instance of the bullet or decimal definition. An ordered list restarts its count at `start`
/// on its own nesting `level` (0-based).
struct ListDef {
    id: usize,
    abstract_id: usize,
    level: usize,
    /// The first number of an ordered list (1 included); None for bullets.
    start: Option<usize>,
}

struct ListCtx {
    numbering: usize,
    /// The next paragraph of the current item is its first (it carries the number or bullet).
    item_start: bool,
}

struct TableCtx {
    rows: Vec<TableRow>,
    cells: Vec<TableCell>,
    cell: Vec<Paragraph>,
    head: bool,
}

/// Turns Markdown events into paragraphs and tables.
struct Converter<'f> {
    base_style: Option<&'static str>,
    /// Footnote content by [`footnote_key`].
    footnotes: &'f HashMap<String, Vec<Paragraph>>,
    /// Footnote numbers in order of reference (Word numbers footnotes the same way).
    footnote_count: usize,
    /// Keys of the footnotes referenced so far.
    referenced: HashSet<String>,
    blocks: Vec<Block>,
    para: Option<Para>,
    bold: usize,
    italic: usize,
    strike: usize,
    underline: usize,
    /// The first heading is the title ([`opens_with_its_title`]).
    titled: bool,
    heading: Option<usize>,
    /// The words of the heading that was read last.
    heading_text: String,
    quote_depth: usize,
    lists: Vec<ListCtx>,
    numberings: Vec<ListDef>,
    code: Option<String>,
    table: Option<TableCtx>,
    skip: usize,
}

impl<'f> Converter<'f> {
    fn new(
        base_style: Option<&'static str>,
        footnotes: &'f HashMap<String, Vec<Paragraph>>,
    ) -> Self {
        Self {
            base_style,
            footnotes,
            footnote_count: 0,
            referenced: HashSet::new(),
            blocks: Vec::new(),
            para: None,
            bold: 0,
            italic: 0,
            strike: 0,
            underline: 0,
            titled: false,
            heading: None,
            heading_text: String::new(),
            quote_depth: 0,
            lists: Vec::new(),
            numberings: Vec::new(),
            code: None,
            table: None,
            skip: 0,
        }
    }

    fn finish(mut self) -> (Vec<Block>, Vec<ListDef>) {
        self.end_para();
        (self.blocks, self.numberings)
    }

    fn run(&mut self, events: Events<'_>) {
        for event in events {
            if self.skip > 0 {
                match event {
                    Event::Start(_) => self.skip += 1,
                    Event::End(_) => self.skip -= 1,
                    _ => {}
                }
                continue;
            }
            self.event(event);
        }
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some(code) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.text(&text, false);
                }
            }
            Event::Code(text) => self.text(&text, true),
            Event::InlineMath(text) | Event::DisplayMath(text) => self.text(&text, true),
            Event::SoftBreak => self.text(" ", false),
            Event::HardBreak => {
                let run = Run::new().add_break(BreakType::TextWrapping);
                self.para_mut().push(run);
            }
            Event::Rule => {
                self.end_para();
                self.blocks.push(Block::Paragraph(Box::new(
                    Paragraph::new()
                        .align(AlignmentType::Center)
                        .add_run(Run::new().add_text("*\u{2003}*\u{2003}*")),
                )));
            }
            Event::FootnoteReference(label) => self.footnote_reference(&label),
            Event::TaskListMarker(done) => {
                self.text(if done { "\u{2612} " } else { "\u{2610} " }, false);
            }
            Event::InlineHtml(tag) => self.inline_html(&tag),
            // Other raw HTML is not carried into Word.
            Event::Html(_) => {}
        }
    }

    /// The tags the editor writes for what Markdown has no signs for: underlined text, and emphasis inside a word.
    fn inline_html(&mut self, tag: &str) {
        let Some((name, open)) = rich::formatting_tag(tag) else {
            return;
        };
        let count = match name {
            "u" => &mut self.underline,
            "strong" => &mut self.bold,
            "em" => &mut self.italic,
            _ => &mut self.strike,
        };
        *count = if open { *count + 1 } else { count.saturating_sub(1) };
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => self.end_para(),
            Tag::Heading { level, .. } => {
                self.end_para();
                self.heading = Some(heading_number(level));
                self.heading_text.clear();
            }
            Tag::BlockQuote(_) => {
                self.end_para();
                self.quote_depth += 1;
            }
            Tag::CodeBlock(kind) => {
                self.end_para();
                if let CodeBlockKind::Fenced(lang) = &kind {
                    tracing::trace!(lang = %lang, "code block");
                }
                self.code = Some(String::new());
            }
            Tag::List(start) => {
                self.end_para();
                let abstract_id = if start.is_some() {
                    DECIMAL_ABSTRACT
                } else {
                    BULLET_ABSTRACT
                };
                let id = FIRST_NUMBERING + self.numberings.len();
                // Numbers beyond usize (a 20-digit start) are clamped rather than dropped.
                let start = start.map(|s| usize::try_from(s).unwrap_or(usize::MAX));
                self.numberings.push(ListDef {
                    id,
                    abstract_id,
                    level: self.lists.len().min(MAX_LIST_LEVEL),
                    start,
                });
                self.lists.push(ListCtx {
                    numbering: id,
                    item_start: false,
                });
            }
            Tag::Item => {
                self.end_para();
                if let Some(list) = self.lists.last_mut() {
                    list.item_start = true;
                }
            }
            Tag::Table(_) => {
                self.end_para();
                self.table = Some(TableCtx {
                    rows: Vec::new(),
                    cells: Vec::new(),
                    cell: Vec::new(),
                    head: false,
                });
            }
            Tag::TableHead => {
                if let Some(t) = &mut self.table {
                    t.head = true;
                }
            }
            Tag::TableRow | Tag::TableCell => self.end_para(),
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => {
                let para = self.para_mut();
                para.close_link();
                if rich::is_web_url(&dest_url) {
                    para.link = Some((clean(&dest_url), Vec::new()));
                }
            }
            // The alt text stands in for the picture.
            Tag::Image { .. } => self.italic += 1,
            Tag::HtmlBlock | Tag::MetadataBlock(_) => self.skip = 1,
            Tag::FootnoteDefinition(_) => self.skip = 1,
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.end_para(),
            TagEnd::Heading(_) => {
                self.end_para();
                self.heading = None;
                if self.base_style != Some(NOTE_STYLE) {
                    // The essay's own bibliography has the hanging indents of one.
                    self.base_style = crate::export::is_bibliography(&self.heading_text).then_some("Bibliography");
                }
            }
            TagEnd::BlockQuote(_) => {
                self.end_para();
                self.quote_depth = self.quote_depth.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                self.code_block(&code);
            }
            TagEnd::List(_) => {
                self.end_para();
                self.lists.pop();
            }
            TagEnd::Item => self.end_para(),
            TagEnd::TableCell => {
                self.end_para();
                if let Some(t) = &mut self.table {
                    let mut cell = TableCell::new();
                    let paragraphs = std::mem::take(&mut t.cell);
                    if paragraphs.is_empty() {
                        cell = cell.add_paragraph(Paragraph::new());
                    }
                    for p in paragraphs {
                        cell = cell.add_paragraph(p);
                    }
                    t.cells.push(cell);
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                self.end_para();
                if let Some(t) = &mut self.table {
                    let cells = std::mem::take(&mut t.cells);
                    if !cells.is_empty() {
                        t.rows.push(TableRow::new(cells));
                    }
                    t.head = false;
                }
            }
            TagEnd::Table => {
                self.end_para();
                if let Some(t) = self.table.take()
                    && !t.rows.is_empty()
                {
                    self.blocks.push(Block::Table(Box::new(Table::new(t.rows))));
                }
            }
            TagEnd::Emphasis | TagEnd::Image => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                if let Some(p) = &mut self.para {
                    p.close_link();
                }
            }
            _ => {}
        }
    }

    /// The open paragraph, started with the style of its context when there is none.
    fn para_mut(&mut self) -> &mut Para {
        if self.para.is_none() {
            let mut para = Para {
                style: self.base_style,
                in_note: self.base_style == Some(NOTE_STYLE),
                ..Para::default()
            };
            if let Some(n) = self.heading {
                let n = n.clamp(1, 6);
                para.style = Some(match self.titled {
                    true if n == 1 => "Title",
                    titled => HEADING_STYLES[n - 1 - usize::from(titled)],
                });
            } else if self.quote_depth > 0 {
                para.style = Some("Quote");
                if self.quote_depth > 1 {
                    para.indent_left = Some(INDENT * depth_i32(self.quote_depth));
                }
            }
            if self.table.is_none() {
                let level = self.lists.len();
                if let Some(list) = self.lists.last_mut() {
                    let list_level = (level - 1).min(MAX_LIST_LEVEL);
                    if list.item_start && self.base_style != Some(NOTE_STYLE) {
                        para.numbering = Some((list.numbering, list_level));
                    } else {
                        // Later paragraphs of an item line up with its text.
                        para.indent_left = Some(INDENT * depth_i32(level + self.quote_depth));
                    }
                    list.item_start = false;
                }
            }
            self.para = Some(para);
        }
        self.para.get_or_insert_with(Para::default)
    }

    fn end_para(&mut self) {
        let Some(para) = self.para.take() else {
            return;
        };
        let paragraph = para.build();
        match &mut self.table {
            Some(t) => t.cell.push(paragraph),
            None => self.blocks.push(Block::Paragraph(Box::new(paragraph))),
        }
    }

    fn text(&mut self, text: &str, code: bool) {
        if text.is_empty() {
            return;
        }
        if self.heading.is_some() {
            self.heading_text.push_str(text);
        }
        let bold = self.bold > 0 || self.table.as_ref().is_some_and(|t| t.head);
        let italic = self.italic > 0;
        let strike = self.strike > 0;
        let underline = self.underline > 0;
        let para = self.para_mut();
        // The number of a premise stands before the text, which begins at the tab.
        let mut text = Cow::Borrowed(text);
        if let Some((number, rest)) = text.split_once(AFTER_NUMBER) {
            let rest = rest.trim_start().to_owned();
            text = Cow::Owned(format!("{number}\t{rest}"));
            para.style = Some("Premise");
        }
        let text = &*text;
        let in_link = para.link.is_some();
        let mut run = Run::new();
        if code {
            run = run.style("VerbatimChar");
        } else if in_link {
            run = run.style("Hyperlink");
        }
        if bold {
            run = run.bold();
        }
        if italic {
            run = run.italic();
        }
        if strike {
            run = run.strike();
        }
        if underline {
            run = run.underline("single");
        }
        para.push(add_text(run, text));
    }

    fn footnote_reference(&mut self, label: &str) {
        let key = footnote_key(label);
        let Some(content) = self.footnotes.get(&key) else {
            self.text(&format!("[^{label}]"), false);
            return;
        };
        if !self.referenced.insert(key) {
            // Word has no second reference to one footnote; like Pandoc, each reference gets its own note.
            tracing::debug!("a footnote referenced again is repeated as another Word footnote");
        }
        self.footnote_count += 1;
        let number = self.footnote_count;
        // `with_live_numbers` makes this Word's own number.
        let mut paragraphs = content.clone();
        let mark = Run::new()
            .style("FootnoteReference")
            .add_text(format!("{number}\u{00A0}"));
        match paragraphs.first_mut() {
            Some(first) => first
                .children
                .insert(0, ParagraphChild::Run(Box::new(mark))),
            None => paragraphs.push(Paragraph::new().style("FootnoteText").add_run(mark)),
        }
        let note = Footnote {
            id: number,
            content: paragraphs,
        };
        let run = Run::new().add_footnote_reference(note);
        self.para_mut().push(run);
    }

    fn code_block(&mut self, code: &str) {
        let mut para = Para {
            style: Some("SourceCode"),
            ..Para::default()
        };
        if self.quote_depth > 0 || !self.lists.is_empty() {
            para.indent_left = Some(INDENT * depth_i32(self.quote_depth + self.lists.len()));
        }
        let code = code.strip_suffix('\n').unwrap_or(code);
        para.push(add_text(Run::new(), code));
        let paragraph = para.build();
        match &mut self.table {
            Some(t) => t.cell.push(paragraph),
            None => self.blocks.push(Block::Paragraph(Box::new(paragraph))),
        }
    }
}

/// The style of the text of footnotes.
const NOTE_STYLE: &str = "FootnoteText";

const HEADING_STYLES: [&str; 6] = [
    "Heading1", "Heading2", "Heading3", "Heading4", "Heading5", "Heading6",
];

fn heading_number(level: HeadingLevel) -> usize {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn depth_i32(depth: usize) -> i32 {
    i32::try_from(depth.min(16)).unwrap_or(16)
}

/// `text` added to `run`, with tabs as tab elements and line breaks as breaks.
fn add_text(mut run: Run, text: &str) -> Run {
    let text = clean(text);
    let mut first = true;
    for line in text.split('\n') {
        if !first {
            run = run.add_break(BreakType::TextWrapping);
        }
        first = false;
        let line = line.strip_suffix('\r').unwrap_or(line);
        let mut first_piece = true;
        for piece in line.split('\t') {
            if !first_piece {
                run = run.add_tab();
            }
            first_piece = false;
            if !piece.is_empty() {
                run = run.add_text(piece);
            }
        }
    }
    run
}

#[cfg(test)]
mod tests {
    use docx_rs::{RunChild, TableCellContent, TableChild, TableRowChild};

    use super::*;

    fn paragraphs(blocks: &[Block]) -> Vec<&Paragraph> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p.as_ref()),
                Block::Table(_) => None,
            })
            .collect()
    }

    fn style(p: &Paragraph) -> Option<&str> {
        p.property.style.as_ref().map(|s| s.val.as_str())
    }

    /// Text of a paragraph including its hyperlinks.
    fn text(p: &Paragraph) -> String {
        let mut out = String::new();
        for child in &p.children {
            match child {
                ParagraphChild::Run(r) => out.push_str(&run_text(r)),
                ParagraphChild::Hyperlink(h) => {
                    for c in &h.children {
                        if let ParagraphChild::Run(r) = c {
                            out.push_str(&run_text(r));
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn run_text(r: &Run) -> String {
        let mut out = String::new();
        for c in &r.children {
            match c {
                RunChild::Text(t) => out.push_str(&t.text),
                RunChild::Tab(_) => out.push('\t'),
                RunChild::Break(_) => out.push('\n'),
                RunChild::FootnoteReference(_) => out.push_str("[fn]"),
                _ => {}
            }
        }
        out
    }

    fn footnotes(p: &Paragraph) -> Vec<String> {
        let mut out = Vec::new();
        for child in &p.children {
            if let ParagraphChild::Run(r) = child {
                for c in &r.children {
                    if let RunChild::FootnoteReference(f) = c {
                        out.push(f.content.iter().map(text).collect::<Vec<_>>().join("\n"));
                    }
                }
            }
        }
        out
    }

    #[test]
    fn blocks_keep_structure_and_styles() {
        let md = "---\ntitle: x\n---\n\n# Title\n\nSome *em* and **strong** and `code` with a [link](https://example.org) \
                  and an [entry](cb://entry/1).[^n]\n\n> Quoted\n> text\n\n- one\n- two\n  1. nested\n\n3. three\n4. four\n\n\
                  ```\nfn main() {\n\tx();\n}\n```\n\n---\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n<div>raw</div>\n\n- [x] done\n\n\
                  ![a picture](p.png)\n\n[^n]: A *note*.\n\n    Second paragraph.\n";
        let refs = References {
            heading: "References",
            entries: vec![{
                let mut r = Rich::new();
                r.text("Seneca. 1917. ")
                    .italic("Letters")
                    .text(". ")
                    .link("https://e.org", "https://e.org");
                r
            }],
        };
        let (blocks, lists) = convert(md, Some(refs));
        let paras = paragraphs(&blocks);
        let texts: Vec<String> = paras.iter().map(|p| text(p)).collect();
        assert_eq!(style(paras[0]), Some("Title"));
        assert_eq!(texts[0], "Title");
        assert_eq!(
            texts[1],
            "Some em and strong and code with a link and an entry.[fn]"
        );
        assert_eq!(footnotes(paras[1]), ["1\u{a0}A note.\nSecond paragraph."]);
        assert_eq!(style(paras[2]), Some("Quote"));
        assert_eq!(texts[2], "Quoted text");
        assert_eq!(&texts[3..8], ["one", "two", "nested", "three", "four"]);
        assert!(paras[3].has_numbering && paras[6].has_numbering);
        // Bullets, the nested numbers, the list starting at 3, and the task list.
        assert_eq!(lists.len(), 4);
        assert_eq!(lists[0].abstract_id, BULLET_ABSTRACT);
        assert_eq!((lists[0].level, lists[0].start), (0, None));
        assert_eq!(lists[1].abstract_id, DECIMAL_ABSTRACT);
        assert_eq!((lists[1].level, lists[1].start), (1, Some(1)));
        assert_eq!((lists[2].level, lists[2].start), (0, Some(3)));
        assert_eq!(lists[3].start, None);
        assert_eq!(style(paras[8]), Some("SourceCode"));
        assert_eq!(texts[8], "fn main() {\n\tx();\n}");
        assert_eq!(texts[9], "*\u{2003}*\u{2003}*");
        // The raw HTML block is skipped; the task marker and image alt text remain.
        assert_eq!(texts[10], "\u{2612} done");
        assert_eq!(texts[11], "a picture");
        assert_eq!(style(paras[12]), Some("Heading1"));
        assert_eq!(texts[12], "References");
        assert_eq!(style(paras[13]), Some("Bibliography"));
        assert_eq!(texts[13], "Seneca. 1917. Letters. https://e.org");
        assert_eq!(paras.len(), 14);

        let tables: Vec<&Table> = blocks
            .iter()
            .filter_map(|b| match b {
                Block::Table(t) => Some(t.as_ref()),
                Block::Paragraph(_) => None,
            })
            .collect();
        assert_eq!(tables.len(), 1);
        let cells: Vec<String> = tables[0]
            .rows
            .iter()
            .flat_map(|TableChild::TableRow(row)| row.cells.iter())
            .flat_map(|TableRowChild::TableCell(cell)| cell.children.iter())
            .filter_map(|c| match c {
                TableCellContent::Paragraph(p) => Some(text(p)),
                _ => None,
            })
            .collect();
        assert_eq!(cells, ["A", "B", "1", "2"]);
    }

    #[test]
    fn unknown_footnotes_and_control_characters() {
        let (blocks, _) = convert("Missing note[^x] and a bell \u{7} and a tab\tend.", None);
        let paras = paragraphs(&blocks);
        assert_eq!(
            text(paras[0]),
            "Missing note[^x] and a bell  and a tab\tend."
        );
        assert_eq!(clean("a\u{0}b\u{FFFE}c\td"), "abc\td");
    }

    #[test]
    fn premises_have_their_number_at_the_side() {
        let md = format!("(1){AFTER_NUMBER} All *men* are mortal.\n\n(2){AFTER_NUMBER} **So** is he.\n\nFrom (1) it follows.\n");
        let (blocks, _) = convert(&md, None);
        let paragraphs = paragraphs(&blocks);
        let read: Vec<_> = paragraphs.iter().map(|p| (style(p), text(p))).collect();
        assert_eq!(read[0], (Some("Premise"), "(1)\tAll men are mortal.".to_owned()));
        assert_eq!(read[1], (Some("Premise"), "(2)\tSo is he.".to_owned()));
        assert_eq!(read[2], (None, "From (1) it follows.".to_owned()));
    }

    #[test]
    fn the_package_reopens() {
        let bytes = build("# Hello\n\nWorld.", None).expect("docx");
        let doc = docx_rs::read_docx(&bytes).expect("re-opens");
        assert!(!doc.document.children.is_empty());
    }

    #[test]
    fn word_numbers_the_notes_and_opens_their_links() {
        let md = "One[^a] and two[^b].\n\n## Bibliography\n\nSeneca. *Letters*.\n\n## After\n\nEnd.\n\n\
                  [^b]: Two.\n[^a]: See <https://example.org/a?b=1&c=2>.\n";
        let (blocks, lists) = convert(md, None);
        assert!(lists.is_empty());
        let paras = paragraphs(&blocks);
        assert_eq!((style(paras[2]), style(paras[4])), (Some("Bibliography"), None));
        let mut doc = base_document();
        for p in paras {
            doc = doc.add_paragraph(p.clone());
        }
        let parts = doc.build();
        let notes = String::from_utf8(with_live_numbers(parts.footnotes)).expect("text");
        assert_eq!(notes.matches("<w:footnoteRef />").count(), 2, "{notes}");
        assert!(!notes.contains(">1\u{a0}<") && !notes.contains("r:id="), "{notes}");
        assert!(notes.contains("HYPERLINK \"https://example.org/a?b=1&amp;c=2\"") || notes.contains("HYPERLINK &quot;https"), "{notes}");
        let document = String::from_utf8(parts.document).expect("text");
        assert_eq!(document.matches("<w:footnoteReference w:id=").count(), 2);
        assert_eq!(document.matches("w:val=\"FootnoteReference\"").count(), 2, "{document}");
        let rels = String::from_utf8(parts.document_rels).expect("text");
        assert!(rels.contains("footnotes.xml"), "{rels}");
    }

    #[test]
    fn footnote_labels_match_without_regard_to_case() {
        let (blocks, _) = convert(
            "Fear.[^Note] Again.[^NOTE] Gro\u{df}.[^STRASSE]\n\n[^note]: Seneca, letter 13.\n\n\
             [^stra\u{df}e]: Street.\n",
            None,
        );
        let paras = paragraphs(&blocks);
        assert_eq!(text(paras[0]), "Fear.[fn] Again.[fn] Gro\u{df}.[fn]");
        assert_eq!(
            footnotes(paras[0]),
            [
                "1\u{a0}Seneca, letter 13.",
                "2\u{a0}Seneca, letter 13.",
                "3\u{a0}Street."
            ]
        );
        assert_eq!(footnote_key("Stra\u{df}e"), footnote_key("STRASSE"));
        assert_eq!(
            footnote_key("\u{3a3}\u{3b1}\u{3c2}"),
            footnote_key("\u{3c3}\u{391}\u{3a3}")
        );
    }

    #[test]
    fn section_rules_never_hide_text() {
        // A `---` rule followed by text, and a `...` line, are not metadata blocks in the middle of an essay.
        let md =
            "Intro.\n\n---\nSecond section.\n\nMore.\n\n...\n\nThe end.\n\n---\nlast: line\n---\n";
        let (blocks, _) = convert(md, None);
        let texts: Vec<String> = paragraphs(&blocks).iter().map(|p| text(p)).collect();
        for want in ["Intro.", "Second section.", "More.", "...", "The end."] {
            assert!(texts.iter().any(|t| t == want), "{want} missing: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.contains("last: line")), "{texts:?}");
        // Real front matter, at the very start only, is left out.
        let (blocks, _) = convert("---\ntitle: x\n---\nBody.\n", None);
        let texts: Vec<String> = paragraphs(&blocks).iter().map(|p| text(p)).collect();
        assert_eq!(texts, ["Body."]);
        // An essay that opens with a rule keeps its first section.
        let (blocks, _) = convert("---\nOpening.\n\n---\nNext.\n", None);
        let texts: Vec<String> = paragraphs(&blocks).iter().map(|p| text(p)).collect();
        assert!(texts.iter().any(|t| t == "Opening."), "{texts:?}");
    }

    #[test]
    fn every_ordered_list_restarts_its_count() {
        let md = "1. a\n2. b\n3. c\n\nBetween.\n\n1. again\n\n- bullet\n\n  4. nested from four\n";
        let bytes = build(md, None).expect("docx");
        let doc = docx_rs::read_docx(&bytes).expect("re-opens");
        /// (level, start) of each restart.
        type Restarts = Vec<(usize, Option<usize>)>;
        let overrides: Vec<(usize, Restarts)> = doc
            .numberings
            .numberings
            .iter()
            .filter(|n| n.id >= FIRST_NUMBERING)
            .map(|n| {
                (
                    n.abstract_num_id,
                    n.level_overrides
                        .iter()
                        .map(|o| (o.level, o.override_start))
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            overrides,
            [
                (DECIMAL_ABSTRACT, vec![(0, Some(1))]),
                (DECIMAL_ABSTRACT, vec![(0, Some(1))]),
                (BULLET_ABSTRACT, vec![]),
                // The nested list restarts on its own level, which its paragraphs use.
                (DECIMAL_ABSTRACT, vec![(1, Some(4))]),
            ]
        );
    }
}
