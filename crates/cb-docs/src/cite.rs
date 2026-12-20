//! Citations and bibliographies from stored keys.
//!
//! Keys are never generated here: [`BibItem::key`] is the stored `entries.cite_key` / `resources.cite_key` (§4.4), so
//! a key in an essay always resolves to the same item on hover, export and reconcile. The key is passed through
//! untouched: it is the Pandoc key (`[@key]`, the CSL `id`), and the HTML anchor of the item's bibliography entry
//! (`id="ref-<key>"`).
//!
//! Styles. In-text citations follow the author-date systems: `AuthorYear` is Harvard ("(Seneca 1917, p. 13)"),
//! `Chicago` the Chicago author-date system ("(Seneca 1917, 13)", reference list "References"), `Apa` APA 7
//! ("(Seneca, 1917, p. 13)") and `Mla` MLA 9 ("(Seneca 13)", "Works Cited"). `Pandoc` keeps the key (`[@key, 13]`)
//! and its bibliography is a YAML `references:` block (CSL YAML) that `pandoc --citeproc` reads; where text must be
//! rendered (HTML, DOCX, print) Pandoc falls back to Chicago author-date, citeproc's default style.
//!
//! Names. An author written "Family, Given" is taken as written. Otherwise the last word is the family name ("Simone
//! de Beauvoir" -> "Beauvoir, Simone de"), a trailing "Jr."/"Sr."/"II"/"III"/"IV" is a suffix, a single word is a
//! mononym ("Seneca"), and a name with "the", "of", "and", "for", a digit or more than four words is used as written
//! ("Seneca the Younger", "Gregory of Nyssa", organizations).
//!
//! Items. A `venue` makes the item part of a container (article, encyclopedia entry, chapter): its title is quoted
//! and the venue is italic. Without a venue the title is italic (a book or other standalone work). A DOI is preferred
//! to the URL and shown as `https://doi.org/<doi>`. A missing year is "n.d." in the author-date styles; a negative
//! year is BCE.

use std::collections::HashSet;

use cb_types::CiteStyle;

use crate::rich::{self, Rich};

mod notes;

pub use notes::{Source, Work, note, quote_text, same_work, works};

/// One citable item (an entry or a cited source).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct BibItem {
    /// The stored cite key (`[@key]` in essays); never generated or changed here.
    pub key: String,
    pub authors: Vec<String>,
    pub year: Option<i32>,
    pub title: String,
    pub venue: Option<String>,
    pub url: Option<String>,
    pub doi: Option<String>,
}

/// An inline citation of `item` in `style`, with an optional locator (a page or section, e.g. "13").
/// `CiteStyle::Pandoc` gives the key itself (`[@key]`, `[@key, 13]`).
///
/// The other styles give Markdown in parentheses: "(Seneca 1917, p. 13)" (AuthorYear), "(Seneca 1917, 13)"
/// (Chicago), "(Seneca, 1917, p. 13)" (APA), "(Seneca 13)" (MLA). A locator that is a page number or range gets
/// "p."/"pp." where the style wants it (an existing "p."/"pp."/"page" label is recognised); any other locator ("chap.
/// 3", "Letter 13", "*passim*") is kept as written: it is Markdown, as in Pandoc.
#[must_use]
pub fn inline(item: &BibItem, style: CiteStyle, locator: Option<&str>) -> String {
    match Rendered::of(style) {
        None => pandoc_inline(&item.key, locator),
        Some(r) => {
            let text = inline_rich(item, r, locator, false);
            if text.is_empty() {
                String::new()
            } else {
                format!("({})", text.to_markdown())
            }
        }
    }
}

/// A Markdown bibliography of `items` in `style` (Chicago, MLA, APA; ordered as the style requires).
///
/// A `## References` (`## Works Cited` for MLA) heading, then one paragraph per item, sorted by the first author's
/// family name (the title when there is no author), then year and title. Items with the same key appear once (the
/// first wins). `CiteStyle::Pandoc` gives a YAML metadata block with a CSL `references:` list instead. No items give
/// an empty string.
#[must_use]
pub fn bibliography(items: &[BibItem], style: CiteStyle) -> String {
    let refs: Vec<&BibItem> = items.iter().collect();
    bibliography_of(&refs, style)
}

/// A Markdown block quote of `quote`, followed by an attribution line when there is one
/// (`> ...` then `>` and `> — Seneca, *Moral Letters* 13 [@seneca-letters-13]`, §1 F4).
///
/// The quotation is never changed: each of its lines gets the `> ` marker (blank lines a bare `>`), so a one-line
/// quote appears verbatim in the result. The attribution (Markdown, as given) follows as its own paragraph inside the
/// quote, after an em dash; a hyphen there would make it a list item.
#[must_use]
pub fn quote_block(quote: &str, attribution: Option<&str>) -> String {
    let mut out = String::with_capacity(quote.len() + 16);
    push_quoted_lines(&mut out, quote);
    if let Some(attr) = attribution.map(str::trim).filter(|a| !a.is_empty()) {
        out.push_str("\n>\n");
        let mut lines = attr.lines();
        if let Some(first) = lines.next() {
            out.push_str("> \u{2014} ");
            out.push_str(first.trim_end());
        }
        for line in lines {
            out.push('\n');
            push_quoted_line(&mut out, line);
        }
    }
    out
}

fn push_quoted_lines(out: &mut String, text: &str) {
    let mut first = true;
    for line in text.split('\n') {
        if !first {
            out.push('\n');
        }
        first = false;
        push_quoted_line(out, line.strip_suffix('\r').unwrap_or(line));
    }
}

fn push_quoted_line(out: &mut String, line: &str) {
    if line.trim().is_empty() {
        out.push('>');
    } else {
        out.push_str("> ");
        out.push_str(line);
    }
}

// ---- styles ----------------------------------------------------------------------------------------------------

/// A style whose citations are rendered as text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rendered {
    AuthorYear,
    Chicago,
    Apa,
    Mla,
}

impl Rendered {
    /// The rendered style for `style`; None for Pandoc (keys kept).
    pub(crate) fn of(style: CiteStyle) -> Option<Self> {
        match style {
            CiteStyle::AuthorYear => Some(Rendered::AuthorYear),
            CiteStyle::Chicago => Some(Rendered::Chicago),
            CiteStyle::Apa => Some(Rendered::Apa),
            CiteStyle::Mla => Some(Rendered::Mla),
            CiteStyle::Pandoc => None,
        }
    }

    /// The style used where text must be rendered (HTML, DOCX, print): Pandoc is Chicago author-date, citeproc's
    /// default.
    pub(crate) fn for_output(style: CiteStyle) -> Self {
        Self::of(style).unwrap_or(Rendered::Chicago)
    }

    /// The bibliography heading.
    pub(crate) fn heading(self) -> &'static str {
        match self {
            Rendered::Mla => "Works Cited",
            Rendered::AuthorYear | Rendered::Chicago | Rendered::Apa => "References",
        }
    }
}

/// The bibliography of `items` (see [`bibliography`]).
pub(crate) fn bibliography_of(items: &[&BibItem], style: CiteStyle) -> String {
    let items = unique_sorted(items);
    if items.is_empty() {
        return String::new();
    }
    match Rendered::of(style) {
        None => pandoc_references(&items),
        Some(r) => {
            let mut out = format!("## {}\n", r.heading());
            for item in items {
                out.push('\n');
                out.push_str(&rich::guard_block_start(entry(item, r).to_markdown()));
                out.push('\n');
            }
            out
        }
    }
}

/// `items` without repeated keys (the first wins), in bibliography order.
pub(crate) fn unique_sorted<'a>(items: &[&'a BibItem]) -> Vec<&'a BibItem> {
    let mut seen = HashSet::new();
    let mut out: Vec<&BibItem> = items
        .iter()
        .copied()
        .filter(|i| seen.insert(i.key.as_str()))
        .collect();
    out.sort_by_cached_key(|i| sort_key(i));
    out
}

fn sort_key(item: &BibItem) -> (String, i64, String, String) {
    let lead = names(item)
        .first()
        .map(Name::sort_name)
        .unwrap_or_else(|| sortable_title(title(item)));
    // Items without a year sort after dated ones by the same author.
    let year = item.year.map_or(i64::MAX, i64::from);
    (lead, year, sortable_title(title(item)), item.key.clone())
}

/// Lowercase, without leading punctuation and a leading English article.
fn sortable_title(t: &str) -> String {
    let t = t
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = t.strip_prefix(article) {
            return rest.to_owned();
        }
    }
    t
}

/// One bibliography entry of `item`.
pub(crate) fn entry(item: &BibItem, style: Rendered) -> Rich {
    match style {
        Rendered::Chicago => chicago_entry(item),
        Rendered::Apa => apa_entry(item),
        Rendered::Mla => mla_entry(item),
        Rendered::AuthorYear => harvard_entry(item),
    }
}

/// Sentences joined by spaces, each ended with a period unless it already ends a sentence.
#[derive(Default)]
struct Sentences {
    out: Rich,
}

impl Sentences {
    fn push(&mut self, mut piece: Rich, terminate: bool) {
        if piece.is_empty() {
            return;
        }
        if terminate {
            piece.terminate();
        }
        if !self.out.is_empty() {
            self.out.text(" ");
        }
        self.out.append(&piece);
    }

    fn text(&mut self, s: &str) {
        let mut r = Rich::new();
        r.text(s);
        self.push(r, true);
    }

    fn italic(&mut self, s: &str) {
        let mut r = Rich::new();
        r.italic(s);
        self.push(r, true);
    }

    fn link(&mut self, url: &str, terminate: bool) {
        let mut r = Rich::new();
        r.link(url, url);
        self.push(r, terminate);
    }
}

/// `“Title.”` (the period inside the quotes, unless the title ends a sentence already).
fn quoted_title(t: &str, open: &str, close: &str, period: bool) -> Rich {
    let mut r = Rich::new();
    r.text(open).text(t);
    if period && !rich::ends_sentence(t) {
        r.text(".");
    }
    r.text(close);
    r
}

fn chicago_entry(item: &BibItem) -> Rich {
    let names = names(item);
    let year = year_or_nd(item);
    let mut s = Sentences::default();
    let title_piece = |s: &mut Sentences| {
        if venue(item).is_some() {
            s.push(
                quoted_title(title(item), "\u{201C}", "\u{201D}", true),
                true,
            );
        } else {
            s.italic(title(item));
        }
    };
    if names.is_empty() {
        title_piece(&mut s);
        s.text(&year);
    } else {
        s.text(&author_list(&names, Rendered::Chicago));
        s.text(&year);
        title_piece(&mut s);
    }
    if let Some(v) = venue(item) {
        s.italic(v);
    }
    if let Some(url) = link(item) {
        s.link(&url, true);
    }
    s.out
}

fn apa_entry(item: &BibItem) -> Rich {
    let names = names(item);
    let year = format!("({})", year_or_nd(item));
    let mut s = Sentences::default();
    let title_piece = |s: &mut Sentences| {
        if venue(item).is_some() {
            s.text(title(item));
        } else {
            s.italic(title(item));
        }
    };
    if names.is_empty() {
        title_piece(&mut s);
        s.text(&year);
    } else {
        s.text(&author_list(&names, Rendered::Apa));
        s.text(&year);
        title_piece(&mut s);
    }
    if let Some(v) = venue(item) {
        s.italic(v);
    }
    if let Some(url) = link(item) {
        s.link(&url, false);
    }
    s.out
}

fn mla_entry(item: &BibItem) -> Rich {
    let names = names(item);
    let mut s = Sentences::default();
    if !names.is_empty() {
        s.text(&author_list(&names, Rendered::Mla));
    }
    // Then the title, and the container elements separated by commas, ended by a period.
    let mut tail = Rich::new();
    let mut first = true;
    let mut add = |tail: &mut Rich, piece: Rich| {
        if !first {
            tail.text(", ");
        }
        first = false;
        tail.append(&piece);
    };
    if let Some(v) = venue(item) {
        s.push(
            quoted_title(title(item), "\u{201C}", "\u{201D}", true),
            true,
        );
        let mut r = Rich::new();
        r.italic(v);
        add(&mut tail, r);
    } else {
        s.italic(title(item));
    }
    if let Some(y) = year_text(item) {
        let mut r = Rich::new();
        r.text(&y);
        add(&mut tail, r);
    }
    if let Some(url) = link(item) {
        let mut r = Rich::new();
        r.link(&url, &url);
        add(&mut tail, r);
    }
    s.push(tail, true);
    s.out
}

fn harvard_entry(item: &BibItem) -> Rich {
    let names = names(item);
    let year = format!("({})", year_or_nd(item));
    let mut out = Rich::new();
    let container = venue(item);
    let title_rich = |quoted: bool| {
        let mut r = Rich::new();
        if quoted {
            r.text("\u{2018}").text(title(item)).text("\u{2019}");
        } else {
            r.italic(title(item));
        }
        r
    };
    if names.is_empty() {
        out.append(&title_rich(container.is_some()));
        out.text(" ").text(&year);
    } else {
        out.text(&author_list(&names, Rendered::AuthorYear))
            .text(" ")
            .text(&year)
            .text(" ");
        out.append(&title_rich(container.is_some()));
    }
    if let Some(v) = container {
        out.text(", ").italic(v);
    }
    out.terminate();
    if let Some(url) = link(item) {
        out.text(" Available at: ").link(&url, &url).text(".");
    }
    out
}

// ---- in-text ---------------------------------------------------------------------------------------------------

/// The text inside the parentheses of an in-text citation ("Seneca 1917, 13"); `suppress_author` drops the names
/// (Pandoc's `-@key`). Empty when nothing is left (MLA without author and locator).
pub(crate) fn inline_rich(
    item: &BibItem,
    style: Rendered,
    locator: Option<&str>,
    suppress_author: bool,
) -> Rich {
    let mut who = Rich::new();
    if !suppress_author {
        let names = names(item);
        if names.is_empty() {
            let short = short_title(title(item));
            if venue(item).is_some() {
                who.append(&quoted_title(short, "\u{201C}", "\u{201D}", false));
            } else {
                who.italic(short);
            }
        } else {
            who.text(&in_text_names(&names, style));
        }
    }
    let loc = locator.and_then(Locator::parse);
    let year = year_or_nd(item);
    let mut out = Rich::new();
    match style {
        Rendered::Chicago | Rendered::AuthorYear => {
            out.append(&who);
            if !out.is_empty() {
                out.text(" ");
            }
            out.text(&year);
            if let Some(l) = &loc {
                out.text(", ");
                l.push_to(&mut out, style);
            }
        }
        Rendered::Apa => {
            out.append(&who);
            if !out.is_empty() {
                out.text(", ");
            }
            out.text(&year);
            if let Some(l) = &loc {
                out.text(", ");
                l.push_to(&mut out, style);
            }
        }
        Rendered::Mla => {
            out.append(&who);
            if let Some(l) = &loc {
                if !out.is_empty() {
                    out.text(" ");
                }
                l.push_to(&mut out, style);
            }
        }
    }
    out
}

/// A locator: pages (numbers or ranges) or anything else ("chap. 3").
#[derive(Clone, Debug, PartialEq, Eq)]
enum Locator {
    Pages { text: String, plural: bool },
    Other(String),
}

impl Locator {
    fn parse(s: &str) -> Option<Locator> {
        let t = s.trim();
        if t.is_empty() {
            return None;
        }
        for label in ["pages", "page", "pp.", "pp", "p.", "pg.", "p"] {
            if let Some(head) = t.get(..label.len())
                && head.eq_ignore_ascii_case(label)
            {
                let rest = t[label.len()..].trim_start();
                if rest.starts_with(|c: char| c.is_ascii_digit()) {
                    return Some(Locator::pages(rest));
                }
            }
        }
        if t.starts_with(|c: char| c.is_ascii_digit()) {
            return Some(Locator::pages(t));
        }
        Some(Locator::Other(t.to_owned()))
    }

    /// Page numbers with ranges written with an en dash.
    fn pages(s: &str) -> Locator {
        let mut text = String::with_capacity(s.len());
        let chars: Vec<char> = s.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '-' {
                let run = chars[i..].iter().take_while(|&&d| d == '-').count();
                let before = text
                    .chars()
                    .last()
                    .is_some_and(|d: char| d.is_alphanumeric());
                let after = chars
                    .get(i + run)
                    .is_some_and(|d: &char| d.is_alphanumeric());
                if before && after && run <= 2 {
                    text.push('\u{2013}');
                } else {
                    text.extend(std::iter::repeat_n('-', run));
                }
                i += run;
                continue;
            }
            text.push(c);
            i += 1;
        }
        let plural = text.contains(['\u{2013}', ',', '&']) || text.contains(" and ");
        Locator::Pages { text, plural }
    }

    /// Appends the locator as `style` writes it. A locator that is not a page number is the writer's own Markdown
    /// (as in Pandoc's `[@key, *passim*]`) and is kept as written.
    fn push_to(&self, out: &mut Rich, style: Rendered) {
        match (self, style) {
            (Locator::Other(t), _) => {
                out.markdown(t);
            }
            (Locator::Pages { text, .. }, Rendered::Chicago | Rendered::Mla) => {
                out.text(text);
            }
            (Locator::Pages { text, plural }, Rendered::Apa | Rendered::AuthorYear) => {
                out.text(if *plural { "pp. " } else { "p. " }).text(text);
            }
        }
    }
}

/// Characters a Pandoc citation key may contain after its first character (internal punctuation only); the same
/// set as `cb_text::md`.
pub(crate) fn is_key_punct(c: char) -> bool {
    matches!(
        c,
        ':' | '.' | '#' | '$' | '%' | '&' | '-' | '+' | '?' | '<' | '>' | '~' | '/'
    )
}

/// `@key`, or `@{key}` when the key would not read back unbraced.
fn pandoc_key(key: &str) -> String {
    let mut chars = key.chars();
    let plain = chars
        .next()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && key
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || is_key_punct(c))
        && !key.ends_with(is_key_punct);
    if plain {
        format!("@{key}")
    } else {
        format!("@{{{key}}}")
    }
}

fn pandoc_inline(key: &str, locator: Option<&str>) -> String {
    let k = pandoc_key(key);
    let locator = locator.map(pandoc_locator);
    match locator.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("[{k}, {l}]"),
        None => format!("[{k}]"),
    }
}

/// `locator` made safe inside `[@key, ...]`: a `;` would start another citation item (one without a key, so the
/// whole bracket would stop being a citation), a bracket would end or break it, and a line break could end the
/// paragraph. `;` becomes `,`, brackets become parentheses, and line breaks become spaces.
fn pandoc_locator(locator: &str) -> String {
    locator
        .chars()
        .map(|c| match c {
            ';' => ',',
            '[' => '(',
            ']' => ')',
            '\r' | '\n' => ' ',
            c => c,
        })
        .collect()
}

/// A YAML metadata block with the CSL `references:` of `items` (already sorted and unique).
fn pandoc_references(items: &[&BibItem]) -> String {
    use std::fmt::Write as _;
    let y = rich::yaml_string;
    let mut out = String::from("---\nreferences:\n");
    for item in items {
        let _ = writeln!(out, "- id: {}", y(&item.key));
        let kind = if venue(item).is_some() {
            "article-journal"
        } else if link(item).is_some() {
            "webpage"
        } else {
            "book"
        };
        let _ = writeln!(out, "  type: {kind}");
        let names = names(item);
        if !names.is_empty() {
            out.push_str("  author:\n");
            for n in &names {
                if n.literal || n.family.is_empty() {
                    let _ = writeln!(out, "  - literal: {}", y(&n.literal_text()));
                    continue;
                }
                let _ = writeln!(out, "  - family: {}", y(&n.family));
                if !n.given.is_empty() {
                    let _ = writeln!(out, "    given: {}", y(&n.given));
                }
                if !n.suffix.is_empty() {
                    let _ = writeln!(out, "    suffix: {}", y(&n.suffix));
                }
            }
        }
        let _ = writeln!(out, "  title: {}", y(title(item)));
        if let Some(v) = venue(item) {
            let _ = writeln!(out, "  container-title: {}", y(v));
        }
        if let Some(year) = item.year {
            let _ = writeln!(out, "  issued:\n    date-parts:\n    - [{year}]");
        }
        if let Some(doi) = doi(item) {
            let _ = writeln!(out, "  DOI: {}", y(&doi));
        }
        if let Some(url) = item.url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            let _ = writeln!(out, "  URL: {}", y(url));
        }
    }
    out.push_str("...\n");
    out
}

// ---- item fields -----------------------------------------------------------------------------------------------

fn title(item: &BibItem) -> &str {
    let t = item.title.trim();
    if t.is_empty() { "Untitled" } else { t }
}

/// The title before a subtitle (`Title: Subtitle`).
fn short_title(t: &str) -> &str {
    match t.split_once(':') {
        Some((head, _)) if !head.trim().is_empty() => head.trim(),
        _ => t,
    }
}

fn venue(item: &BibItem) -> Option<&str> {
    item.venue
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn year_text(item: &BibItem) -> Option<String> {
    item.year.map(|y| {
        if y < 0 {
            format!("{} BCE", y.unsigned_abs())
        } else {
            y.to_string()
        }
    })
}

fn year_or_nd(item: &BibItem) -> String {
    year_text(item).unwrap_or_else(|| "n.d.".to_owned())
}

/// The DOI without a resolver or `doi:` prefix.
fn doi(item: &BibItem) -> Option<String> {
    let raw = item.doi.as_deref()?.trim();
    let lower = raw.to_ascii_lowercase();
    let mut rest = raw;
    for prefix in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ] {
        if lower.starts_with(prefix) {
            rest = raw[prefix.len()..].trim();
            break;
        }
    }
    (!rest.is_empty()).then(|| rest.to_owned())
}

/// The DOI link, else the URL when it is a web address (anything else, such as `javascript:`, is never linked).
fn link(item: &BibItem) -> Option<String> {
    doi(item)
        .map(|d| format!("https://doi.org/{d}"))
        .or_else(|| {
            item.url
                .as_deref()
                .map(str::trim)
                .filter(|u| rich::is_web_url(u))
                .map(str::to_owned)
        })
}

// ---- names -----------------------------------------------------------------------------------------------------

/// A personal name split for citation, or a literal one (organization, epithet).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Name {
    family: String,
    given: String,
    suffix: String,
    literal: bool,
}

/// Words that make a name literal ("Seneca the Younger", "Gregory of Nyssa", "Society for ...").
const CONNECTORS: [&str; 6] = ["the", "of", "and", "for", "&", "on"];

fn is_suffix(word: &str) -> bool {
    matches!(
        word.trim_end_matches('.').to_ascii_lowercase().as_str(),
        "jr" | "sr" | "ii" | "iii" | "iv"
    )
}

impl Name {
    pub(crate) fn parse(raw: &str) -> Option<Name> {
        let s = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        if s.is_empty() {
            return None;
        }
        let Some((before, after)) = s.split_once(',') else {
            return Some(Name::natural_order(&s));
        };
        let before = before.trim();
        let rest: Vec<&str> = after.split(',').map(str::trim).collect();
        if rest.len() == 1 && is_suffix(rest[0]) {
            // "Martin Luther King, Jr."
            let mut n = Name::natural_order(before);
            n.suffix = rest[0].to_owned();
            return Some(n);
        }
        if before.is_empty() {
            return Some(Name::literal(&s));
        }
        Some(Name {
            family: before.to_owned(),
            given: rest.first().copied().unwrap_or_default().to_owned(),
            suffix: rest.get(1..).map(|r| r.join(", ")).unwrap_or_default(),
            literal: false,
        })
    }

    fn literal(s: &str) -> Name {
        Name {
            family: s.to_owned(),
            literal: true,
            ..Name::default()
        }
    }

    fn natural_order(s: &str) -> Name {
        let mut words: Vec<&str> = s.split(' ').filter(|w| !w.is_empty()).collect();
        let mut suffix = "";
        if words.len() > 2 && words.last().is_some_and(|w| is_suffix(w)) {
            suffix = words.pop().unwrap_or_default();
        }
        let literal = words.len() > 4
            || words
                .iter()
                .any(|w| CONNECTORS.contains(w) || w.chars().any(|c| c.is_ascii_digit()));
        if literal {
            return Name::literal(s);
        }
        match words.split_last() {
            Some((family, given)) => Name {
                family: (*family).to_owned(),
                given: given.join(" "),
                suffix: suffix.to_owned(),
                literal: false,
            },
            None => Name::literal(s),
        }
    }

    fn literal_text(&self) -> String {
        if self.literal {
            self.family.clone()
        } else {
            self.natural()
        }
    }

    fn sort_name(&self) -> String {
        let base = if self.literal {
            self.family.clone()
        } else {
            format!("{} {}", self.family, self.given)
        };
        base.trim_start_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    }

    /// Lowercase particles at the end of the given names ("Simone de" -> "de").
    fn particles(&self) -> (&str, &str) {
        let words: Vec<&str> = self.given.split(' ').collect();
        let keep = words
            .iter()
            .rposition(|w| !w.starts_with(char::is_lowercase))
            .map_or(0, |i| i + 1);
        let split = words[..keep].iter().map(|w| w.len() + 1).sum::<usize>();
        let split = split.min(self.given.len());
        let (given, particles) = self.given.split_at(split);
        (given.trim(), particles.trim())
    }

    /// The family name as cited in the text (APA keeps particles: "de Beauvoir").
    fn short(&self, style: Rendered) -> String {
        if self.literal {
            return self.family.clone();
        }
        let (_, particles) = self.particles();
        if style == Rendered::Apa && !particles.is_empty() {
            format!("{particles} {}", self.family)
        } else {
            self.family.clone()
        }
    }

    /// "Family, Given, Suffix" (Chicago and MLA, first author).
    fn inverted(&self) -> String {
        if self.literal || self.given.is_empty() {
            return join_nonempty(&[&self.family, &self.suffix], ", ");
        }
        join_nonempty(&[&self.family, &self.given, &self.suffix], ", ")
    }

    /// "Given Family Suffix" (Chicago and MLA, later authors).
    fn natural(&self) -> String {
        if self.literal {
            return self.family.clone();
        }
        join_nonempty(&[&self.given, &self.family, &self.suffix], " ")
    }

    /// "Family, I. I., Suffix" (APA and Harvard).
    fn initialed(&self, style: Rendered) -> String {
        if self.literal {
            return self.family.clone();
        }
        let (given, particles) = self.particles();
        let family = if style == Rendered::Apa && !particles.is_empty() {
            format!("{particles} {}", self.family)
        } else {
            self.family.clone()
        };
        let initials = initials(if style == Rendered::Apa {
            given
        } else {
            &self.given
        });
        join_nonempty(&[&family, &initials, &self.suffix], ", ")
    }
}

fn join_nonempty(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

/// "Jean-Paul" -> "J.-P.", "J.R.R." -> "J. R. R.", lowercase particles skipped.
fn initials(given: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for word in given.split(' ') {
        if !word.starts_with(|c: char| c.is_uppercase()) {
            continue;
        }
        let parts: Vec<String> = word
            .split('-')
            .filter_map(|part| {
                if part.contains('.') {
                    let letters: Vec<String> = part
                        .split('.')
                        .filter_map(|p| p.chars().find(|c| c.is_alphabetic()))
                        .map(|c| format!("{c}."))
                        .collect();
                    (!letters.is_empty()).then(|| letters.join(" "))
                } else {
                    part.chars()
                        .find(|c| c.is_alphabetic())
                        .map(|c| format!("{c}."))
                }
            })
            .collect();
        if !parts.is_empty() {
            out.push(parts.join("-"));
        }
    }
    out.join(" ")
}

fn names(item: &BibItem) -> Vec<Name> {
    item.authors.iter().filter_map(|a| Name::parse(a)).collect()
}

/// The author list of a bibliography entry.
fn author_list(names: &[Name], style: Rendered) -> String {
    match style {
        Rendered::Chicago => {
            if names.len() > 10 {
                // Chicago: more than ten authors -> the first seven, then "et al."
                let shown: Vec<String> =
                    names.iter().take(7).enumerate().map(chicago_name).collect();
                format!("{}, et al", shown.join(", "))
            } else {
                let shown: Vec<String> = names.iter().enumerate().map(chicago_name).collect();
                series(&shown, "and", true)
            }
        }
        Rendered::Mla => match names {
            [one] => one.inverted(),
            [a, b] => format!("{}, and {}", a.inverted(), b.natural()),
            [first, ..] => format!("{}, et al", first.inverted()),
            [] => String::new(),
        },
        Rendered::Apa => {
            let all: Vec<String> = names.iter().map(|n| n.initialed(Rendered::Apa)).collect();
            match all.as_slice() {
                [] => String::new(),
                [one] => one.clone(),
                [init @ .., last] if all.len() <= 20 => format!("{}, & {last}", init.join(", ")),
                // APA: more than twenty authors -> the first nineteen, an ellipsis, then the last.
                [.., last] => format!("{}, . . . {last}", all[..19].join(", ")),
            }
        }
        Rendered::AuthorYear => {
            let all: Vec<String> = names
                .iter()
                .map(|n| n.initialed(Rendered::AuthorYear))
                .collect();
            if all.len() > 3 {
                format!("{} et al.", all[0])
            } else {
                series(&all, "and", false)
            }
        }
    }
}

fn chicago_name((i, n): (usize, &Name)) -> String {
    if i == 0 { n.inverted() } else { n.natural() }
}

/// "a", "a and b" (`oxford`: "a, and b" when the first is inverted), "a, b, and c".
fn series(items: &[String], conj: &str, oxford: bool) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => {
            if oxford && a.contains(',') {
                format!("{a}, {conj} {b}")
            } else {
                format!("{a} {conj} {b}")
            }
        }
        [init @ .., last] => {
            let comma = if oxford { "," } else { "" };
            format!("{}{comma} {conj} {last}", init.join(", "))
        }
    }
}

/// The names in an in-text citation.
fn in_text_names(names: &[Name], style: Rendered) -> String {
    let short: Vec<String> = names.iter().map(|n| n.short(style)).collect();
    let et_al_from = match style {
        Rendered::Apa | Rendered::Mla => 3,
        Rendered::Chicago | Rendered::AuthorYear => 4,
    };
    if short.len() >= et_al_from {
        return format!("{} et al.", short[0]);
    }
    match style {
        Rendered::Apa => series(&short, "&", false),
        Rendered::Chicago => series(&short, "and", true),
        Rendered::Mla | Rendered::AuthorYear => series(&short, "and", false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, authors: &[&str], year: Option<i32>, title: &str) -> BibItem {
        BibItem {
            key: key.into(),
            authors: authors.iter().map(|a| (*a).to_owned()).collect(),
            year,
            title: title.into(),
            ..BibItem::default()
        }
    }

    #[test]
    fn names_parse() {
        let n = |s: &str| Name::parse(s).expect("name");
        assert_eq!(n("Seneca").inverted(), "Seneca");
        assert_eq!(n("Simone de Beauvoir").inverted(), "Beauvoir, Simone de");
        assert_eq!(n("Beauvoir, Simone de").natural(), "Simone de Beauvoir");
        assert_eq!(
            n("Simone de Beauvoir").initialed(Rendered::Apa),
            "de Beauvoir, S."
        );
        assert_eq!(n("Simone de Beauvoir").short(Rendered::Apa), "de Beauvoir");
        assert_eq!(n("Simone de Beauvoir").short(Rendered::Chicago), "Beauvoir");
        assert_eq!(
            n("Martin Luther King Jr.").inverted(),
            "King, Martin Luther, Jr."
        );
        assert_eq!(
            n("Martin Luther King, Jr.").natural(),
            "Martin Luther King Jr."
        );
        assert_eq!(
            n("Jean-Paul Sartre").initialed(Rendered::Apa),
            "Sartre, J.-P."
        );
        assert_eq!(
            n("J.R.R. Tolkien").initialed(Rendered::Apa),
            "Tolkien, J. R. R."
        );
        assert_eq!(n("Seneca the Younger").inverted(), "Seneca the Younger");
        assert_eq!(
            n("Gregory of Nyssa").short(Rendered::Mla),
            "Gregory of Nyssa"
        );
        assert_eq!(n("  Marcus   Aurelius ").inverted(), "Aurelius, Marcus");
        assert_eq!(
            n("World Health Organization Regional Office").short(Rendered::Apa),
            "World Health Organization Regional Office"
        );
        assert!(Name::parse("   ").is_none());
    }

    #[test]
    fn inline_styles() {
        let seneca = BibItem {
            venue: None,
            ..item(
                "seneca-letters-13",
                &["Seneca"],
                Some(1917),
                "Moral Letters",
            )
        };
        assert_eq!(
            inline(&seneca, CiteStyle::Pandoc, None),
            "[@seneca-letters-13]"
        );
        assert_eq!(
            inline(&seneca, CiteStyle::Pandoc, Some(" 13 ")),
            "[@seneca-letters-13, 13]"
        );
        assert_eq!(
            inline(&seneca, CiteStyle::Chicago, Some("13")),
            "(Seneca 1917, 13)"
        );
        assert_eq!(
            inline(&seneca, CiteStyle::AuthorYear, Some("13")),
            "(Seneca 1917, p. 13)"
        );
        assert_eq!(
            inline(&seneca, CiteStyle::Apa, Some("pp. 12-14")),
            "(Seneca, 1917, pp. 12\u{2013}14)"
        );
        assert_eq!(
            inline(&seneca, CiteStyle::Mla, Some("p. 13")),
            "(Seneca 13)"
        );
        assert_eq!(inline(&seneca, CiteStyle::Mla, None), "(Seneca)");
        assert_eq!(
            inline(&seneca, CiteStyle::Chicago, Some("Letter 13")),
            "(Seneca 1917, Letter 13)"
        );
        let undated = item("x", &["Seneca"], None, "Moral Letters");
        assert_eq!(inline(&undated, CiteStyle::Apa, None), "(Seneca, n.d.)");
        let two = item(
            "dg",
            &["Gilles Deleuze", "Félix Guattari"],
            Some(1987),
            "A Thousand Plateaus",
        );
        assert_eq!(
            inline(&two, CiteStyle::Apa, None),
            "(Deleuze & Guattari, 1987)"
        );
        assert_eq!(
            inline(&two, CiteStyle::Chicago, None),
            "(Deleuze and Guattari 1987)"
        );
        let three = item("t", &["A One", "B Two", "C Three"], Some(2020), "T");
        assert_eq!(
            inline(&three, CiteStyle::Chicago, None),
            "(One, Two, and Three 2020)"
        );
        assert_eq!(inline(&three, CiteStyle::Apa, None), "(One et al., 2020)");
        assert_eq!(inline(&three, CiteStyle::Mla, None), "(One et al.)");
        let anon = item("a", &[], Some(2001), "Beowulf: A New Translation");
        assert_eq!(inline(&anon, CiteStyle::Mla, Some("12")), "(*Beowulf* 12)");
        let bce = item("ar", &["Aristotle"], Some(-350), "Nicomachean Ethics");
        assert_eq!(
            inline(&bce, CiteStyle::Chicago, None),
            "(Aristotle 350 BCE)"
        );
    }

    #[test]
    fn braced_keys_when_needed() {
        assert_eq!(pandoc_key("seneca-letters-13"), "@seneca-letters-13");
        assert_eq!(pandoc_key("a key"), "@{a key}");
        assert_eq!(pandoc_key("ends-"), "@{ends-}");
        assert_eq!(pandoc_key("-starts"), "@{-starts}");
    }

    #[test]
    fn locators() {
        assert_eq!(Locator::parse(""), None);
        assert_eq!(
            Locator::parse("pp. 3--5"),
            Some(Locator::Pages {
                text: "3\u{2013}5".into(),
                plural: true
            })
        );
        assert_eq!(
            Locator::parse("p13"),
            Some(Locator::Pages {
                text: "13".into(),
                plural: false
            })
        );
        assert_eq!(
            Locator::parse("part 2"),
            Some(Locator::Other("part 2".into()))
        );
        assert_eq!(
            Locator::parse("12, 15"),
            Some(Locator::Pages {
                text: "12, 15".into(),
                plural: true
            })
        );
    }

    #[test]
    fn quote_blocks() {
        assert_eq!(quote_block("We suffer more.", None), "> We suffer more.");
        assert_eq!(
            quote_block(
                "Line one\n\nLine two",
                Some("Seneca, *Moral Letters* 13 [@seneca-letters-13]")
            ),
            "> Line one\n>\n> Line two\n>\n> \u{2014} Seneca, *Moral Letters* 13 [@seneca-letters-13]"
        );
        assert_eq!(quote_block("q", Some("  ")), "> q");
    }
}
