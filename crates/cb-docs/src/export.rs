//! Export and print: Markdown with the bibliography resolved, HTML (comrak), print HTML and DOCX (docx-rs), plus the
//! Markdown form of a book entry. Pandoc `[@key]` citations in `md` are resolved against `bib` in `style`.
//!
//! Citations are found exactly as the save-time reconcile finds them (`cb_text::md::cite_keys`). A key that is not in
//! `bib` is left as written, and only the items actually cited appear in the bibliography. In HTML, DOCX and print,
//! `CiteStyle::Pandoc` is rendered as Chicago author-date (citeproc's default); links to book entries
//! (`cb://entry/<id>`) keep their text but lose the link, which would not open outside the app. Raw HTML in the essay
//! is not copied into HTML output. An essay with a "Bibliography" section of its own gets no other.

use std::borrow::Cow;
use std::fmt::Write as _;

use cb_types::{
    AttributionStatus, CiteStyle, EntryDetail, HeadlinePref, RefinementKind, RefinementStatus,
    SuggestionState,
};
use comrak::nodes::NodeValue;

use crate::citations;
use crate::cite::{self, BibItem, Rendered};
use crate::docx_out;
use crate::error::ExportError;
use crate::front_matter;
use crate::paper;
use crate::rich::{self, escape_html, escape_markdown};

/// An HTML fragment of `md` with citations and the bibliography rendered in `style`.
///
/// Each rendered citation links to its entry in a closing `<section class="references">`, whose paragraphs carry
/// `id="ref-<key>"`. The fragment has no `<html>`, `<head>` or charset declaration, so it is for embedding: the HTML
/// export (`ExportFormat::Html`) writes [`html_page`], which declares UTF-8 (the rendered citations hold curly quotes
/// and dashes that a reader guessing the encoding would garble).
#[must_use]
pub fn html(md: &str, bib: &[BibItem], style: CiteStyle) -> String {
    let style = Rendered::for_output(style);
    let md = &*with_numbered_premises(md);
    let own = has_bibliography(md);
    let rw = citations::rewrite(md, bib, style, !own);
    let mut out = premises_set_apart(markdown_to_html(&rw.text));
    if own {
        out = with_own_bibliography(&out);
    } else if !rw.cited.is_empty() {
        out.push_str(&bibliography_html(&rw.cited, style));
    }
    out
}

/// Stands behind the number of a premise until it is laid out. No text has it: it is a letter for private use.
pub(crate) const AFTER_NUMBER: char = '\u{E0F1}';

/// `md` with the numbers of its premises, which [`AFTER_NUMBER`] follows, and of the references to them.
fn with_numbered_premises(md: &str) -> Cow<'_, str> {
    if !md.contains("(@") {
        return Cow::Borrowed(md);
    }
    let md = md.replace(AFTER_NUMBER, "");
    Cow::Owned(cb_text::premises::numbered(&md, AFTER_NUMBER.encode_utf8(&mut [0; 4])).into_owned())
}

/// The premises of a page with their numbers beside the text.
fn premises_set_apart(page: String) -> String {
    let mut out = String::with_capacity(page.len());
    let mut rest = page.as_str();
    while let Some(at) = rest.find(AFTER_NUMBER) {
        let (before, after) = (&rest[..at], &rest[at + AFTER_NUMBER.len_utf8()..]);
        match before.rsplit_once("<p>") {
            Some((above, number)) if number.starts_with('(') => {
                out.push_str(above);
                out.push_str(&format!("<p class=\"premise\"><span class=\"number\">{number}</span>"));
            }
            _ => out.push_str(before),
        }
        rest = after.strip_prefix(' ').unwrap_or(after);
    }
    out + rest
}

/// The essay has a section called "Bibliography", which the editor makes.
fn has_bibliography(md: &str) -> bool {
    cb_text::md::outline(md).iter().any(|h| is_bibliography(&h.text))
}

/// Whether a heading is the one of the bibliography.
pub(crate) fn is_bibliography(heading: &str) -> bool {
    heading.trim().trim_end_matches(':').eq_ignore_ascii_case("bibliography")
}

/// The page with the paragraphs under the heading "Bibliography" set like references, with hanging indents.
fn with_own_bibliography(page: &str) -> String {
    let lines = || page.split_inclusive('\n');
    let level = |l: &str| l.strip_prefix("<h").and_then(|r| r.as_bytes().first()).filter(|b| b.is_ascii_digit()).copied();
    let is_it = |l: &&str| {
        let text = l.trim_end().split_once('>').and_then(|(_, r)| r.rsplit_once("</h")).map(|(t, _)| t);
        level(l).is_some() && text.is_some_and(is_bibliography)
    };
    let Some(heading) = lines().filter(is_it).last().and_then(level) else { return page.to_owned() };
    let last = lines().enumerate().filter(|(_, l)| is_it(l)).last().map(|(ix, _)| ix);
    let mut out = String::with_capacity(page.len() + 64);
    let mut inside = false;
    for (ix, l) in lines().enumerate() {
        let ends = level(l).is_some_and(|n| n <= heading) || l.starts_with("<section");
        if inside && ends {
            out.push_str("</section>\n");
            inside = false;
        }
        if Some(ix) == last {
            out.push_str("<section class=\"references\">\n");
            inside = true;
        }
        out.push_str(l);
    }
    if inside {
        out.push_str("</section>\n");
    }
    out
}

/// `md` with the essay's title above it, for a reader who has only the exported file. A text that opens with a top
/// heading has its title already, also one whose first line the title was taken from, and an essay nobody named has none.
#[must_use]
pub fn with_title<'a>(md: &'a str, title: &str) -> Cow<'a, str> {
    let body = front_matter::body(md);
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let opens_with_one = body.trim_start().starts_with("# ");
    let unnamed = title.is_empty() || cb_types::title::is_untitled(&title);
    if unnamed || opens_with_one || is_first_line(body, &title) {
        return Cow::Borrowed(md);
    }
    Cow::Owned(format!("# {}\n\n{}", escape_markdown(&title), body.trim_start_matches('\n')))
}

/// Whether `title` is what the app made of the first line of `body`.
fn is_first_line(body: &str, title: &str) -> bool {
    let mut first = body.trim_start().lines().next().unwrap_or_default().to_owned();
    // A title has no footnotes.
    while let Some(at) = first.find("[^")
        && let Some(end) = first[at..].find(']')
    {
        first.replace_range(at..=at + end, "");
    }
    let plain: String = first.trim_start_matches(['#', ' ']).chars().filter(|c| !matches!(c, '*' | '_' | '`' | '\\')).collect();
    cb_types::title_from_line(&plain).is_some_and(|t| t == title)
}

/// A DOCX document of `md` with citations and the bibliography rendered in `style`. The bytes re-open with docx-rs.
///
/// Headings, paragraphs, emphasis, code, block quotes, bullet and numbered lists (nested), tables, links, footnotes
/// (as Word footnotes) and thematic breaks are kept; images become their alt text. The bibliography follows the text
/// with hanging indents.
pub fn docx(md: &str, bib: &[BibItem], style: CiteStyle) -> Result<Vec<u8>, ExportError> {
    let style = Rendered::for_output(style);
    let md = &*with_numbered_premises(md);
    let rw = citations::rewrite(md, bib, style, false);
    let references = (!rw.cited.is_empty() && !has_bibliography(md)).then(|| docx_out::References {
        heading: style.heading(),
        entries: cite::unique_sorted(&rw.cited)
            .into_iter()
            .map(|item| cite::entry(item, style))
            .collect(),
    });
    docx_out::build(&rw.text, references)
}

/// `md` with citations rendered in `style` and the bibliography appended.
///
/// Premises and references to them have their numbers. Nothing else in the text changes. With `CiteStyle::Pandoc` the `[@key]` citations stay and the cited items are
/// appended as a CSL YAML `references:` block, so `pandoc --citeproc` can render the file in any style. Without a
/// resolvable citation the text is returned as it is.
#[must_use]
pub fn markdown_with_bib(md: &str, bib: &[BibItem], style: CiteStyle) -> String {
    let md = &*cb_text::premises::numbered(md, "");
    match Rendered::of(style) {
        None => {
            let cited = citations::cited(md, bib);
            if cited.is_empty() {
                return md.to_owned();
            }
            append_block(md, &cite::bibliography_of(&cited, style))
        }
        Some(r) => {
            let rw = citations::rewrite(md, bib, r, false);
            if rw.cited.is_empty() || has_bibliography(md) {
                return rw.text;
            }
            append_block(&rw.text, &cite::bibliography_of(&rw.cited, style))
        }
    }
}

/// `block` after `md`, separated by one blank line.
fn append_block(md: &str, block: &str) -> String {
    let body = md.trim_end();
    if body.is_empty() {
        block.to_owned()
    } else {
        format!("{body}\n\n{block}")
    }
}

/// Standalone HTML with print CSS (serif, 72-character measure, page margins); opened with `App::open_url` for
/// printing.
///
/// A UTF-8 page titled `title`, with the [`html`] fragment in an `<article>`, the print stylesheet inline, and a
/// one-line script that opens the browser's print dialog once the page has loaded.
#[must_use]
pub fn print_html(md: &str, bib: &[BibItem], style: CiteStyle, title: &str) -> String {
    page(md, bib, style, title, "cb-print", PRINT_SCRIPT)
}

/// [`html_page`] on this PC's usual paper, for a program that makes a PDF of it.
#[must_use]
pub fn pdf_html(md: &str, bib: &[BibItem], style: CiteStyle, title: &str) -> String {
    let on_paper = format!("@page {{ size: {};", paper::usual().css());
    html_page(md, bib, style, title).replacen("@page { size: auto;", &on_paper, 1)
}

/// The HTML export: a standalone UTF-8 page titled `title` with the [`html`] fragment in an `<article>` and the
/// reading stylesheet of [`print_html`] (serif, 72-character measure; it prints well too), without the script that
/// opens the print dialog. Additive (§4.15 has only the fragment); `export_doc(.., ExportFormat::Html, ..)` writes
/// this, so every browser and Word read the curly quotes and dashes of the citations correctly.
#[must_use]
pub fn html_page(md: &str, bib: &[BibItem], style: CiteStyle, title: &str) -> String {
    page(md, bib, style, title, "cb-style", "")
}

/// Opens the browser's print dialog once the page has loaded.
const PRINT_SCRIPT: &str =
    "<script>window.addEventListener(\"load\", function () { window.print(); });</script>\n";

/// A standalone page of `md`: UTF-8, titled `title` ("Untitled" when blank), the stylesheet with id `style_id`, then
/// `script` (empty for none) after the article.
fn page(
    md: &str,
    bib: &[BibItem],
    style: CiteStyle,
    title: &str,
    style_id: &str,
    script: &str,
) -> String {
    let body = html(md, bib, style);
    let title = if title.trim().is_empty() {
        "Untitled"
    } else {
        title.trim()
    };
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"generator\" content=\"{app}\">\n<title>{}</title>\n\
         <style id=\"{style_id}\">\n{PRINT_CSS}</style>\n</head>\n<body>\n<article class=\"cb-doc\">\n{body}</article>\n\
         {script}</body>\n</html>\n",
        escape_html(title),
        app = cb_types::APP_NAME
    )
}

/// The print stylesheet: serif type, a 72-character measure, page margins, and page breaks kept away from headings,
/// quotations and code.
const PRINT_CSS: &str = r#"@page { size: auto; margin: 2.5cm 2.2cm; }
:root { color-scheme: light; }
html { font-size: 12pt; }
body {
  margin: 0 auto;
  padding: 2.5rem 1.5rem;
  max-width: 72ch;
  font-family: "Iowan Old Style", "Palatino Linotype", Palatino, "Book Antiqua", Georgia, Cambria, "Times New Roman", serif;
  line-height: 1.5;
  color: #111;
  background: #fff;
  font-kerning: normal;
  hyphens: auto;
}
h1, h2, h3, h4, h5, h6 { line-height: 1.25; font-weight: 600; break-after: avoid; page-break-after: avoid; }
h1 { font-size: 1.9em; margin: 0 0 0.8em; }
h2 { font-size: 1.4em; margin: 1.6em 0 0.6em; }
h3 { font-size: 1.15em; margin: 1.4em 0 0.5em; }
h4, h5, h6 { font-size: 1em; margin: 1.2em 0 0.4em; }
p { margin: 0 0 0.9em; orphans: 3; widows: 3; }
p.premise { padding-left: 3em; }
p.premise .number { display: inline-block; width: 3em; margin-left: -3em; }
blockquote { margin: 1.2em 0 1.2em 1.5em; padding-left: 1em; border-left: 2px solid #888; break-inside: avoid; }
pre, code { font-family: "Cascadia Mono", Consolas, "Courier New", monospace; font-size: 0.88em; }
pre { white-space: pre-wrap; background: #f4f4f4; padding: 0.6em 0.8em; break-inside: avoid; }
table { border-collapse: collapse; margin: 1em 0; break-inside: avoid; }
th, td { border: 1px solid #999; padding: 0.25em 0.6em; text-align: left; vertical-align: top; }
img { max-width: 100%; }
hr { border: none; text-align: center; margin: 1.6em 0; }
hr::after { content: "* * *"; letter-spacing: 0.5em; color: #555; }
a { color: inherit; }
sup { line-height: 0; }
section.footnotes { font-size: 0.9em; margin-top: 2.5em; border-top: 1px solid #bbb; }
section.footnotes ol { padding-left: 1.5em; }
section.footnotes p { margin-bottom: 0.4em; }
section.references { margin-top: 2.5em; }
section.references p { padding-left: 2em; text-indent: -2em; }
@media print {
  body { padding: 0; }
  a { text-decoration: none; }
  pre { background: none; border-left: 2px solid #bbb; }
}
"#;

/// The bibliography of `cited` as an HTML section (anchors `ref-<key>`).
fn bibliography_html(cited: &[&BibItem], style: Rendered) -> String {
    let mut out = format!(
        "<section class=\"references\" id=\"references\">\n<h2>{}</h2>\n",
        escape_html(style.heading())
    );
    for item in cite::unique_sorted(cited) {
        let _ = writeln!(
            out,
            "<p class=\"reference\" id=\"ref-{}\">{}</p>",
            escape_html(&item.key),
            cite::entry(item, style).to_html()
        );
    }
    out.push_str("</section>\n");
    out
}

/// GitHub-flavoured Markdown with footnotes, rendered safely (raw HTML omitted, dangerous URLs dropped), with links to
/// book entries unwrapped. Front matter is left out by the strict rule of [`front_matter`] (comrak's own detection
/// would take an opening `---` rule and the section after it for front matter).
fn markdown_to_html(md: &str) -> String {
    let md = front_matter::body(md);
    let mut options = comrak::Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.footnotes = true;
    let arena = comrak::Arena::new();
    let root = comrak::parse_document(&arena, md, &options);
    let app_links: Vec<_> = root
        .descendants()
        .filter(|n| matches!(&n.data().value, NodeValue::Link(link) if is_app_link(&link.url)))
        .collect();
    for link in app_links {
        let children: Vec<_> = link.children().collect();
        for child in children {
            link.insert_before(child);
        }
        link.detach();
    }
    // Raw HTML is left out, except the tags the editor writes for underlined text and emphasis inside a word.
    for node in root.descendants() {
        let mut data = node.data_mut();
        if let NodeValue::HtmlInline(tag) = &data.value
            && let Some((name, open)) = rich::formatting_tag(tag)
        {
            data.value = NodeValue::Raw(format!("<{}{name}>", if open { "" } else { "/" }));
        }
    }
    let mut out = String::with_capacity(md.len() * 3 / 2);
    if let Err(e) = comrak::format_html(root, &options, &mut out) {
        tracing::warn!(error = %e, "rendering HTML stopped early");
    }
    out
}

/// `cb://...` links point into the app (`cb://entry/<id>`) and do not open elsewhere.
pub(crate) fn is_app_link(url: &str) -> bool {
    url.get(..5)
        .is_some_and(|s| s.eq_ignore_ascii_case("cb://"))
}

// ---- entry Markdown --------------------------------------------------------------------------------------------

/// One book entry as Markdown (the read-only mirror and "copy as Markdown").
///
/// YAML front matter (id, cite key, kind, title, author, source, tags, dates, status and flags), the title as a
/// heading, then the entry's current original **verbatim** (quotations and excerpts as a block quote with their
/// attribution), followed by the sections that have content: Refined, Gloss, Distilled, Attribution, Sources (saved
/// ones), Related, Used in and Earlier versions.
#[must_use]
pub fn entry_markdown(d: &EntryDetail) -> String {
    let s = &d.summary;
    let y = rich::yaml_string;
    let mut out = String::from("---\n");
    let _ = writeln!(out, "id: {}", y(&s.id.to_string()));
    let _ = writeln!(out, "cite_key: {}", y(&s.cite_key));
    let _ = writeln!(out, "kind: {}", y(kind_name(s.kind)));
    let _ = writeln!(out, "title: {}", y(&s.title));
    if let Some(author) = author(d) {
        let _ = writeln!(out, "author: {}", y(&author));
    }
    if let Some(source) = d.user_source.as_deref().filter(|v| !v.trim().is_empty()) {
        let _ = writeln!(out, "source: {}", y(source));
    }
    let tags: Vec<String> = s.tags.iter().map(|t| y(&t.name)).collect();
    let _ = writeln!(out, "tags: [{}]", tags.join(", "));
    let _ = writeln!(out, "created: {}", s.created_at);
    let _ = writeln!(out, "updated: {}", s.updated_at);
    let _ = writeln!(out, "status: {}", y(status_name(s.status)));
    for (flag, on) in [
        ("pinned", s.pinned),
        ("starred", s.starred),
        ("private", s.private),
        ("archived", s.archived),
    ] {
        if on {
            let _ = writeln!(out, "{flag}: true");
        }
    }
    out.push_str("---\n\n");

    let title = if s.title.trim().is_empty() {
        "Untitled"
    } else {
        s.title.trim()
    };
    let _ = writeln!(out, "# {}\n", escape_markdown(title));

    let current = d.originals.iter().max_by_key(|o| o.version);
    if let Some(original) = current {
        if s.kind.is_verbatim() {
            let attribution = quote_attribution(d);
            out.push_str(&cite::quote_block(&original.text, attribution.as_deref()));
            out.push('\n');
        } else {
            out.push_str(original.text.trim_end());
            out.push('\n');
        }
    }
    let version = current.map(|o| o.version);
    let ok_for_version = |kind: fn(RefinementKind) -> bool| {
        d.refinements.iter().rev().find(|r| {
            Some(r.original_version) == version && r.status == RefinementStatus::Ok && kind(r.kind)
        })
    };

    if !s.kind.is_verbatim() {
        let chosen = match d.headline {
            HeadlinePref::Refinement(id) => d.refinements.iter().find(|r| r.id == id),
            HeadlinePref::Auto => ok_for_version(|k| {
                matches!(k, RefinementKind::Rephrase(_) | RefinementKind::UserEdit)
            }),
            HeadlinePref::Original => None,
        };
        if let Some(r) = chosen {
            section(&mut out, "Refined", r.text.trim_end());
        }
    }
    if let Some(r) = ok_for_version(|k| k == RefinementKind::Gloss) {
        section(&mut out, "Gloss", r.text.trim_end());
    }
    let distilled: Vec<&str> = d
        .refinements
        .iter()
        .filter(|r| r.kind == RefinementKind::Distilled && r.status == RefinementStatus::Ok)
        .map(|r| r.text.trim())
        .collect();
    if !distilled.is_empty() {
        let list: Vec<String> = distilled.iter().map(|t| list_item(t)).collect();
        section(&mut out, "Distilled", &list.join("\n"));
    }
    if let Some(a) = &d.attribution {
        let mut lines = vec![format!("- Status: {}", attribution_status(a.status))];
        if let Some(found) = a.found_author.as_deref().filter(|v| !v.trim().is_empty()) {
            lines.push(format!("- Author: {}", escape_markdown(found.trim())));
        }
        if let Some(claimed) = a.claimed_author.as_deref().filter(|v| !v.trim().is_empty())
            && a.found_author.as_deref() != Some(claimed)
        {
            lines.push(format!(
                "- Attributed to: {}",
                escape_markdown(claimed.trim())
            ));
        }
        if let Some(work) = a.work.as_deref().filter(|v| !v.trim().is_empty()) {
            lines.push(format!("- Work: *{}*", escape_markdown(work.trim())));
        }
        if let Some(url) = a.evidence_url.as_deref().filter(|v| !v.trim().is_empty()) {
            let mut r = rich::Rich::new();
            r.link(url.trim(), url.trim());
            lines.push(format!("- Evidence: {}", r.to_markdown()));
        }
        section(&mut out, "Attribution", &lines.join("\n"));
    }
    let saved: Vec<String> = d
        .resources
        .iter()
        .filter(|r| r.state == SuggestionState::Saved)
        .map(|r| {
            let res = &r.resource;
            let item = BibItem {
                key: res.id.to_string(),
                authors: res.authors.clone(),
                year: res.year,
                title: res.title.clone(),
                venue: res.venue.clone(),
                url: (!res.url.trim().is_empty()).then(|| res.url.clone()),
                doi: res.doi.clone(),
            };
            format!("- {}", cite::entry(&item, Rendered::Chicago).to_markdown())
        })
        .collect();
    if !saved.is_empty() {
        section(&mut out, "Sources", &saved.join("\n"));
    }
    if !d.related.is_empty() {
        let list: Vec<String> = d
            .related
            .iter()
            .map(|r| {
                let title = if r.title.trim().is_empty() {
                    "Untitled"
                } else {
                    r.title.trim()
                };
                format!("- [{}](cb://entry/{})", escape_markdown(title), r.id)
            })
            .collect();
        section(&mut out, "Related", &list.join("\n"));
    }
    if !d.placements.is_empty() {
        let list: Vec<String> = d
            .placements
            .iter()
            .map(|p| {
                let title = if p.doc_title.trim().is_empty() {
                    "Untitled"
                } else {
                    p.doc_title.trim()
                };
                list_item(title)
            })
            .collect();
        section(&mut out, "Used in", &list.join("\n"));
    }
    let mut earlier: Vec<_> = d
        .originals
        .iter()
        .filter(|o| Some(o.version) != version)
        .collect();
    if !earlier.is_empty() {
        earlier.sort_by_key(|o| std::cmp::Reverse(o.version));
        let mut body = String::new();
        for o in earlier {
            let _ = write!(
                body,
                "### Version {} ({})\n\n{}\n\n",
                o.version,
                o.created_at,
                o.text.trim_end()
            );
        }
        section(&mut out, "Earlier versions", body.trim_end());
    }
    out
}

fn section(out: &mut String, heading: &str, body: &str) {
    if body.trim().is_empty() {
        return;
    }
    let _ = write!(out, "\n## {heading}\n\n{body}\n");
}

/// A list item of plain text (escaped; later lines indented under it).
fn list_item(text: &str) -> String {
    let escaped: Vec<String> = text.lines().map(escape_markdown).collect();
    format!("- {}", escaped.join("\n  "))
}

/// The author shown for an entry: the verified one, else the stated one.
fn author(d: &EntryDetail) -> Option<String> {
    d.attribution
        .as_ref()
        .and_then(|a| a.found_author.clone())
        .or_else(|| d.summary.author.clone())
        .map(|a| a.trim().to_owned())
        .filter(|a| !a.is_empty())
}

/// "Seneca, *Moral Letters* 13 [@seneca-letters-13]" for a quotation's block quote: the author and work when known,
/// and the entry's cite key.
fn quote_attribution(d: &EntryDetail) -> Option<String> {
    let quote = d.analysis.as_ref().and_then(|a| a.quote.as_ref());
    // The verified author wins over the one named in the text (a misattributed quote shows who really said it).
    let author = author(d)
        .or_else(|| quote.and_then(|q| q.author.clone()))
        .filter(|a| !a.trim().is_empty());
    let work = quote
        .and_then(|q| q.work.clone())
        .or_else(|| d.attribution.as_ref().and_then(|a| a.work.clone()))
        .filter(|w| !w.trim().is_empty());
    let locator = quote
        .and_then(|q| q.locator.clone())
        .filter(|l| !l.trim().is_empty());
    let mut line = String::new();
    if let Some(a) = author {
        line.push_str(&escape_markdown(a.trim()));
    }
    if let Some(w) = work {
        if !line.is_empty() {
            line.push_str(", ");
        }
        let _ = write!(line, "*{}*", escape_markdown(w.trim()));
        if let Some(l) = locator {
            let _ = write!(line, " {}", escape_markdown(l.trim()));
        }
    }
    let key = d.summary.cite_key.trim();
    if !key.is_empty() {
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(&cite::inline(
            &BibItem {
                key: key.to_owned(),
                ..BibItem::default()
            },
            CiteStyle::Pandoc,
            None,
        ));
    }
    (!line.is_empty()).then_some(line)
}

fn kind_name(kind: cb_types::EntryKind) -> &'static str {
    use cb_types::EntryKind as K;
    match kind {
        K::Thought => "thought",
        K::Quote => "quote",
        K::Excerpt => "excerpt",
        K::Question => "question",
        K::Observation => "observation",
        K::Reference => "reference",
        K::Insight => "insight",
    }
}

fn status_name(status: cb_types::EntryStatus) -> &'static str {
    use cb_types::EntryStatus as S;
    match status {
        S::New => "new",
        S::Enriching => "enriching",
        S::Ready => "ready",
        S::Partial => "partial",
        S::Failed => "failed",
        S::Waiting => "waiting",
    }
}

fn attribution_status(status: AttributionStatus) -> &'static str {
    match status {
        AttributionStatus::Verified => "verified",
        AttributionStatus::AttributedOnly => "attributed only",
        AttributionStatus::Misattributed => "misattributed",
        AttributionStatus::Disputed => "disputed",
        AttributionStatus::Conflict => "sources disagree",
        AttributionStatus::NotFound => "not found",
    }
}
