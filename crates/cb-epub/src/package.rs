//! What the book says about itself: where the package is (`META-INF/container.xml`), and in the package the title, the
//! authors, the files of the chapters in their order, and where the contents are.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};

use roxmltree::Node;

use crate::text::{self, title_of, words_of};
use crate::{Book, Chapter, Entry, EpubError, MOST_CHAPTERS, MOST_LINES, Parts, damaged};

const DC: &str = "http://purl.org/dc/elements/1.1/";
const OPF: &str = "http://www.idpf.org/2007/opf";
const OPS: &str = "http://www.idpf.org/2007/ops";
/// Locks that only hide the fonts, which are not read here anyway.
const FONT_LOCKS: [&str; 2] = ["http://www.idpf.org/2008/embedding", "http://ns.adobe.com/pdf/enc#RC"];

struct Item {
    path: String,
    media: String,
    properties: String,
}

pub(crate) fn read<R: Read + Seek>(parts: &mut Parts<R>) -> Result<Book, EpubError> {
    let container = parts.text("META-INF/container.xml")?.ok_or_else(|| damaged("there is no META-INF/container.xml"))?;
    let package_path = {
        let container = text::readable(&container);
        let doc = crate::xml(&container).map_err(|e| damaged(format!("container.xml: {e}")))?;
        let rootfile = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "rootfile");
        rootfile.and_then(|n| n.attribute("full-path")).map(str::to_owned).ok_or_else(|| damaged("no package is named"))?
    };
    let locked = locked_files(parts)?;
    let package = parts.text(&package_path)?.ok_or_else(|| damaged(format!("there is no {package_path}")))?;
    let package = text::readable(&package);
    let doc = crate::xml(&package).map_err(|e| damaged(format!("{package_path}: {e}")))?;
    let base = folder_of(&package_path);

    let metadata = doc.descendants().find(|n| is(n, "metadata"));
    let dc = |name: &str| {
        let named = |n: &Node<'_, '_>| n.is_element() && n.tag_name().name() == name && n.tag_name().namespace() == Some(DC);
        metadata.map(|m| m.descendants().filter(named).collect::<Vec<_>>()).unwrap_or_default()
    };
    let title = dc("title").into_iter().map(title_of).find(|t| !t.is_empty());
    let creators = dc("creator");
    // In older books the authors are marked as such; translators and editors are creators too there.
    let marked: Vec<_> = creators.iter().filter(|n| n.attribute((OPF, "role")) == Some("aut")).collect();
    let authors: Vec<String> = match marked.is_empty() {
        true => creators.iter().map(|n| title_of(*n)).filter(|a| !a.is_empty()).collect(),
        false => marked.into_iter().map(|n| title_of(*n)).filter(|a| !a.is_empty()).collect(),
    };
    let author = match authors.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        [first @ .., last] => Some(format!("{} and {last}", first.join(", "))),
    };

    let mut items: HashMap<String, Item> = HashMap::new();
    for n in doc.descendants().filter(|n| is(n, "item")) {
        let (Some(id), Some(href)) = (n.attribute("id"), n.attribute("href")) else { continue };
        let item = Item {
            path: resolved(&base, href),
            media: n.attribute("media-type").unwrap_or_default().to_owned(),
            properties: n.attribute("properties").unwrap_or_default().to_owned(),
        };
        items.insert(id.to_owned(), item);
    }
    let spine = doc.descendants().find(|n| is(n, "spine"));
    let order: Vec<&Item> = spine
        .map(|s| s.children().filter(|n| is(n, "itemref")).filter_map(|n| items.get(n.attribute("idref")?)).collect())
        .unwrap_or_default();
    if order.is_empty() {
        return Err(damaged("the book has no chapters"));
    }

    let mut chapters = Vec::new();
    // A file is read once, however often the spine names it, as a hostile book could name one a million times.
    let mut seen = HashSet::new();
    for item in order {
        if chapters.len() == MOST_CHAPTERS {
            break;
        }
        if !is_page(item) || !seen.insert(item.path.to_lowercase()) {
            continue;
        }
        if locked.contains(&item.path) {
            return Err(EpubError::Locked);
        }
        let Some(xhtml) = parts.text(&item.path)? else { continue };
        // A page that is not XHTML is left out, rather than the whole book.
        let Ok((blocks, anchors)) = text::chapter(&xhtml) else { continue };
        if blocks.is_empty() {
            continue;
        }
        chapters.push(Chapter { name: None, blocks, path: item.path.clone(), anchors });
    }
    if chapters.is_empty() {
        return Err(damaged("there are no words in the book"));
    }

    let nav = items.values().find(|i| i.properties.split_whitespace().any(|p| p == "nav"));
    let ncx = spine.and_then(|s| s.attribute("toc")).and_then(|id| items.get(id));
    let ncx = ncx.or_else(|| items.values().find(|i| i.media == "application/x-dtbncx+xml"));
    let mut lines = match nav {
        Some(nav) => parts.text(&nav.path)?.map(|t| from_nav(&t, &folder_of(&nav.path))).unwrap_or_default(),
        None => Vec::new(),
    };
    if lines.is_empty()
        && let Some(ncx) = ncx
    {
        lines = parts.text(&ncx.path)?.map(|t| from_ncx(&t, &folder_of(&ncx.path))).unwrap_or_default();
    }
    let (contents, parents) = placed(lines, &chapters);
    // The first line of the contents that goes to each chapter, found in one pass.
    let mut named: Vec<Option<&str>> = vec![None; chapters.len()];
    for e in &contents {
        named[e.chapter].get_or_insert(e.name.as_str());
    }
    for (chapter, named) in chapters.iter_mut().zip(named) {
        let heading = || chapter.blocks.iter().find(|b| matches!(b.kind, crate::Kind::Heading(_))).map(crate::Block::text);
        chapter.name = named.map(str::to_owned).or_else(heading);
    }
    let mut book = Book { title, author, chapters, contents, parents, ..Book::default() };
    book.outline = book.outline_of();
    Ok(book)
}

/// Files whose words are locked (DRM), as `META-INF/encryption.xml` names them.
fn locked_files<R: Read + Seek>(parts: &mut Parts<R>) -> Result<HashSet<String>, EpubError> {
    let Some(text) = parts.text("META-INF/encryption.xml")? else { return Ok(HashSet::new()) };
    let text = text::readable(&text);
    let Ok(doc) = crate::xml(&text) else { return Ok(HashSet::new()) };
    let mut locked = HashSet::new();
    for data in doc.descendants().filter(|n| is(n, "EncryptedData")) {
        let how = data.descendants().find(|n| is(n, "EncryptionMethod")).and_then(|n| n.attribute("Algorithm"));
        if how.is_some_and(|h| FONT_LOCKS.contains(&h)) {
            continue;
        }
        let uri = data.descendants().find(|n| is(n, "CipherReference")).and_then(|n| n.attribute("URI"));
        locked.extend(uri.map(|u| resolved("", u)));
    }
    Ok(locked)
}

fn is(n: &Node<'_, '_>, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name
}

/// A page of words, not a picture or a style sheet.
fn is_page(item: &Item) -> bool {
    let lower = item.path.to_lowercase();
    matches!(item.media.as_str(), "application/xhtml+xml" | "text/html")
        || [".xhtml", ".html", ".htm", ".xml"].iter().any(|e| lower.ends_with(e))
}

/// The folder of a file in the zip, with its slash: "OEBPS/" of "OEBPS/content.opf".
fn folder_of(path: &str) -> String {
    path.rfind('/').map(|at| path[..=at].to_owned()).unwrap_or_default()
}

/// Where a link from a file in `folder` goes, in the zip, without what follows a '#'.
fn resolved(folder: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or_default();
    let href = unescaped(href);
    let mut parts: Vec<&str> = if href.starts_with('/') { Vec::new() } else { folder.split('/').filter(|p| !p.is_empty()).collect() };
    for part in href.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// "%20" and the like in a link.
fn unescaped(href: &str) -> String {
    let bytes = href.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut ix = 0;
    while ix < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[ix], bytes.get(ix + 1).copied().and_then(hex), bytes.get(ix + 2).copied().and_then(hex)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                ix += 3;
            }
            (b, ..) => {
                out.push(b);
                ix += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A line of the contents as the book gives it: how deep, its name, the file, and the place in the file.
type Line = (u8, String, String, Option<String>);

fn line(depth: usize, name: String, folder: &str, href: &str) -> Option<Line> {
    let fragment = href.split_once('#').map(|(_, f)| unescaped(f)).filter(|f| !f.is_empty());
    (!name.is_empty()).then(|| (depth.min(8) as u8, name, resolved(folder, href), fragment))
}

/// The contents of an EPUB 3 book: the list in its `<nav epub:type="toc">`.
fn from_nav(xhtml: &str, folder: &str) -> Vec<Line> {
    let xhtml = text::readable(xhtml);
    let Ok(doc) = crate::xml(&xhtml) else { return Vec::new() };
    let navs: Vec<Node<'_, '_>> = doc.descendants().filter(|n| is(n, "nav")).collect();
    let toc = navs.iter().find(|n| n.attribute((OPS, "type")).is_some_and(|t| t.split_whitespace().any(|t| t == "toc")));
    let Some(toc) = toc.or(navs.first()) else { return Vec::new() };
    let mut lines = Vec::new();
    // How many lists each element is in, found from the outside in: counting the lists around every line instead
    // would grow as the square of how deep a hostile book nests them.
    let mut lists: HashMap<u32, usize> = HashMap::new();
    for n in toc.descendants().skip(1).filter(Node::is_element) {
        let outer = n.parent().and_then(|p| lists.get(&p.id().get()).copied()).unwrap_or(0);
        let within = outer + usize::from(is(&n, "ol") || is(&n, "ul"));
        lists.insert(n.id().get(), within);
        if !is(&n, "li") {
            continue;
        }
        let (li, depth) = (n, within.saturating_sub(1));
        let Some(link) = li.children().find(|n| is(n, "a") || is(n, "span")) else { continue };
        let Some(href) = link.attribute("href") else { continue };
        lines.extend(line(depth, words_of(link), folder, href));
        if lines.len() == MOST_LINES {
            break;
        }
    }
    lines
}

/// The contents of an older book: the points of the `navMap` in `toc.ncx`.
fn from_ncx(xml: &str, folder: &str) -> Vec<Line> {
    let xml = text::readable(xml);
    let Ok(doc) = crate::xml(&xml) else { return Vec::new() };
    let mut lines = Vec::new();
    // How many points each element is in, found from the outside in, as for `nav.xhtml`.
    let mut points: HashMap<u32, usize> = HashMap::new();
    for n in doc.descendants().filter(Node::is_element) {
        let outer = n.parent().and_then(|p| points.get(&p.id().get()).copied()).unwrap_or(0);
        let within = outer + usize::from(is(&n, "navPoint"));
        points.insert(n.id().get(), within);
        if !is(&n, "navPoint") {
            continue;
        }
        let (point, depth) = (n, outer);
        let label = point.children().find(|n| is(n, "navLabel")).map(words_of).unwrap_or_default();
        let Some(src) = point.children().find(|n| is(n, "content")).and_then(|n| n.attribute("src")) else { continue };
        lines.extend(line(depth, label, folder, src));
        if lines.len() == MOST_LINES {
            break;
        }
    }
    lines
}

/// The lines of the contents that go to a chapter, with the block they go to, in the order of the book; and the line
/// each is in, as the book's own list has them one inside another. A line that goes to no chapter (a page of only a
/// picture) goes where the first line in it goes, else it is left out; the lines in a line left out are in the line
/// around it. So a line that comes before the line it is in, in the order of the book, is still in it.
fn placed(lines: Vec<Line>, chapters: &[Chapter]) -> (Vec<Entry>, Vec<Option<usize>>) {
    // The chapters by their files, found once rather than for every line.
    let mut files: HashMap<String, usize> = HashMap::new();
    for (ix, c) in chapters.iter().enumerate() {
        files.entry(c.path.to_ascii_lowercase()).or_insert(ix);
    }
    let mut at: Vec<Option<(usize, usize)>> = lines
        .iter()
        .map(|(_, _, path, fragment)| {
            let chapter = *files.get(&path.to_ascii_lowercase())?;
            let block = fragment.as_ref().and_then(|f| chapters[chapter].anchors.get(f).copied()).unwrap_or(0);
            Some((chapter, block.min(chapters[chapter].blocks.len().saturating_sub(1))))
        })
        .collect();
    // The line each is in, and where the lines in it end, by their depths.
    let count = lines.len();
    let (mut parent, mut end, mut open) = (vec![None; count], vec![count; count], Vec::<usize>::new());
    for (ix, (depth, ..)) in lines.iter().enumerate() {
        while let Some(o) = open.pop_if(|o| lines[*o].0 >= *depth) {
            end[o] = ix;
        }
        parent[ix] = open.last().copied();
        open.push(ix);
    }
    // From the last line back, so that the lines in a line have their places first; each line in it is looked at once.
    for ix in (0..count).rev() {
        let mut inner = ix + 1;
        while at[ix].is_none() && inner < end[ix] {
            at[ix] = at[inner];
            inner = end[inner];
        }
    }
    let kept = |ix: &usize| at[*ix].is_some();
    let mut order: Vec<usize> = (0..count).filter(kept).collect();
    // In the order of the book, which is mostly the order they came in already.
    order.sort_by_key(|ix| (at[*ix], *ix));
    let mut new = vec![usize::MAX; count];
    for (to, from) in order.iter().enumerate() {
        new[*from] = to;
    }
    let around = |ix: usize| {
        let mut up = parent[ix];
        while let Some(p) = up.filter(|p| !kept(p)) {
            up = parent[p];
        }
        up.map(|p| new[p])
    };
    let parents = order.iter().map(|ix| around(*ix)).collect();
    let mut lines: Vec<Option<Line>> = lines.into_iter().map(Some).collect();
    let entries = order
        .iter()
        .map(|ix| {
            let (depth, name, ..) = lines[*ix].take().expect("each line once");
            let (chapter, block) = at[*ix].expect("a kept line has its place");
            Entry { depth, name, chapter, block }
        })
        .collect();
    (entries, parents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_followed_within_the_zip() {
        assert_eq!(resolved("OEBPS/", "text/ch%2001.xhtml#p3"), "OEBPS/text/ch 01.xhtml");
        assert_eq!(resolved("OEBPS/text/", "../toc.ncx"), "OEBPS/toc.ncx");
        assert_eq!(resolved("", "/a/./b.html"), "a/b.html");
        assert_eq!(resolved("a/", "../../../x"), "x");
        assert_eq!(folder_of("content.opf"), "");
    }

    #[test]
    fn lines_are_in_the_lines_the_contents_put_them_in() {
        let paragraphs = vec![crate::Block { kind: crate::Kind::Paragraph, spans: Vec::new() }; 6];
        let chapter = |path: &str, anchors: &[(&str, usize)]| Chapter {
            path: path.to_owned(),
            anchors: anchors.iter().map(|(a, b)| ((*a).to_owned(), *b)).collect(),
            blocks: paragraphs.clone(),
            ..Chapter::default()
        };
        // The Republic's line goes to its words, after its introduction; the Laws' line goes to a page of only a
        // picture, which is not a chapter.
        let chapters = vec![
            chapter("euthyphro.xhtml", &[]),
            chapter("republic.xhtml", &[("intro", 1), ("text", 3), ("book-7", 5)]),
            chapter("laws.xhtml", &[]),
        ];
        let line = |depth: u8, name: &str, path: &str, fragment: Option<&str>| {
            (depth, name.to_owned(), path.to_owned(), fragment.map(str::to_owned))
        };
        let lines = vec![
            line(0, "Euthyphro", "euthyphro.xhtml", None),
            line(1, "Introduction", "euthyphro.xhtml", None),
            line(0, "The Republic", "republic.xhtml", Some("text")),
            line(1, "Introduction and Analysis", "republic.xhtml", Some("intro")),
            line(1, "Book VII", "republic.xhtml", Some("book-7")),
            line(0, "Laws", "laws-opener.xhtml", None),
            line(1, "Book VII", "laws.xhtml", None),
            line(0, "Nowhere", "missing.xhtml", None),
        ];
        let (entries, parents) = placed(lines, &chapters);
        let named: Vec<(&str, usize, usize, Option<&str>)> =
            entries.iter().zip(&parents).map(|(e, p)| (e.name.as_str(), e.chapter, e.block, p.map(|p| entries[p].name.as_str()))).collect();
        assert_eq!(
            named,
            [
                ("Euthyphro", 0, 0, None),
                ("Introduction", 0, 0, Some("Euthyphro")),
                ("Introduction and Analysis", 1, 1, Some("The Republic")),
                ("The Republic", 1, 3, None),
                ("Book VII", 1, 5, Some("The Republic")),
                ("Laws", 2, 0, None),
                ("Book VII", 2, 0, Some("Laws")),
            ]
        );
        // So the introduction is the Republic's, and the Laws are named, though their line went to no chapter.
        let mut book = Book { title: Some("Plato".to_owned()), chapters, contents: entries, parents, ..Book::default() };
        book.outline = book.outline_of();
        assert_eq!(book.place_name(1, 1), "Republic, Introduction and Analysis");
        assert_eq!(book.place_name(1, 5), "Republic, bk. VII");
        assert_eq!(book.place_name(2, 0), "Laws, bk. VII");
        assert_eq!(book.place_name(0, 0), "Euthyphro, Introduction");
    }
}
