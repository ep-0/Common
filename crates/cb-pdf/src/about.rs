//! What the file says about itself: page sizes, the numbers printed on the pages, the outline, title and author.

use std::collections::{HashMap, HashSet};

use hayro_syntax::Pdf;
use hayro_syntax::object::{Array, Dict, MaybeRef, Name, Object, ObjectIdentifier, Stream, String as Bytes};

/// The most entries that are taken from an outline or a tree of names, and the deepest they may nest.
const MOST: usize = 20_000;
const DEEPEST: usize = 32;

pub struct About {
    pub sizes: Vec<(f32, f32)>,
    /// One for each page; empty where the file gives none.
    pub labels: Vec<String>,
    pub contents: Vec<(u8, String, usize)>,
    pub title: Option<String>,
    pub author: Option<String>,
}

impl About {
    pub fn of(pdf: &Pdf) -> About {
        let sizes: Vec<(f32, f32)> = pdf.pages().iter().map(|p| sound(p.render_dimensions())).collect();
        let catalog = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()).unwrap_or_default();
        let said = pdf.metadata();
        let xmp = catalog
            .get::<Stream<'_>>("Metadata")
            .and_then(|s| s.decoded().ok().map(|b| String::from_utf8_lossy(&b).into_owned()))
            .unwrap_or_default();
        let title = said.title.as_deref().and_then(|b| title(&words(b))).or_else(|| title(&xmp_value(&xmp, "dc:title")));
        let author =
            said.author.as_deref().and_then(|b| author(&words(b))).or_else(|| author(&xmp_value(&xmp, "dc:creator")));
        About { labels: labels(&catalog, sizes.len()), contents: contents(pdf, &catalog), sizes, title, author }
    }
}

/// A page's size, or that of an A4 page when the file says something impossible.
fn sound((w, h): (f32, f32)) -> (f32, f32) {
    if w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0 { (w, h) } else { crate::A4 }
}

/// A text of the file as plain words: its encoding undone, control characters gone, spaces single.
pub fn words(bytes: &[u8]) -> String {
    let wide = |rest: &[u8], big: bool| {
        let units = rest.as_chunks::<2>().0.iter().map(|&p| if big { u16::from_be_bytes(p) } else { u16::from_le_bytes(p) });
        char::decode_utf16(units).map(|c| c.unwrap_or(' ')).collect::<String>()
    };
    let text = match bytes {
        [0xFE, 0xFF, rest @ ..] => wide(rest, true),
        [0xFF, 0xFE, rest @ ..] => wide(rest, false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        // Some writers put UTF-8 here without saying so; real text in the old encoding is hardly ever valid UTF-8.
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => bytes.iter().map(|&b| old_letter(b)).collect(),
        },
    };
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A character of the encoding PDFs use for such texts: Latin-1 but for these places.
fn old_letter(byte: u8) -> char {
    const LOW: [char; 8] = ['˘', 'ˇ', 'ˆ', '˙', '˝', '˛', '˚', '˜'];
    const HIGH: [char; 33] = [
        '•', '†', '‡', '…', '—', '–', 'ƒ', '⁄', '‹', '›', '−', '‰', '„', '“', '”', '‘', '’', '‚', '™', 'ﬁ', 'ﬂ', 'Ł', 'Œ',
        'Š', 'Ÿ', 'Ž', 'ı', 'ł', 'œ', 'š', 'ž', ' ', '€',
    ];
    match byte {
        0x18..=0x1F => LOW[usize::from(byte - 0x18)],
        0x80..=0xA0 => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// The first value of a field of the file's XMP description.
fn xmp_value(xmp: &str, field: &str) -> String {
    let Some(start) = xmp.find(&format!("<{field}")) else { return String::new() };
    let rest = &xmp[start..];
    let rest = &rest[..rest.find(&format!("</{field}")).unwrap_or(0)];
    let Some(item) = rest.find("<rdf:li") else { return String::new() };
    let item = &rest[item..];
    let inner = item.find('>').map_or("", |i| &item[i + 1..]);
    let inner = &inner[..inner.find('<').unwrap_or(inner.len())];
    let plain = inner.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'");
    words(plain.replace("&#39;", "'").replace("&amp;", "&").as_bytes())
}

/// A title worth showing: not empty, and not the name of the file it was made from.
fn title(said: &str) -> Option<String> {
    let low = said.to_lowercase();
    let letters = said.chars().filter(|c| c.is_alphabetic()).count();
    let digits = said.chars().filter(char::is_ascii_digit).count();
    let placeholders = ["untitled", "(untitled)", "no title", "title", "unknown", "none", "(anonymous)", "layout 1", "slide 1"];
    const ENDS: [&str; 18] = [
        ".doc", ".docx", ".pdf", ".dvi", ".tex", ".indd", ".qxd", ".qxp", ".ps", ".eps", ".rtf", ".wpd", ".odt", ".txt", ".htm",
        ".html", ".tif", ".fm",
    ];
    let a_file = low.starts_with("microsoft word")
        || low.starts_with("untitled")
        || low.starts_with("pii:")
        || (low.starts_with("document") && low["document".len()..].trim().chars().all(|c| c.is_ascii_digit()))
        || ENDS.iter().any(|end| low.ends_with(end))
        || (!said.contains(' ') && (said.contains('_') || said.contains('\\') || digits > 4));
    let empty = letters == 0 && !(1..=4).contains(&digits);
    (!empty && !a_file && !placeholders.contains(&low.as_str())).then(|| catalogued_title(said))
}

/// A library catalogue's title, as scanned books carry it ("Aristotle on his predecessors; being the first book of
/// his Metaphysics. Translated from ..."), up to where its long description begins: the first ';' or ' : '.
fn catalogued_title(said: &str) -> String {
    let end = [said.find(';'), said.find(" : ")].into_iter().flatten().min().unwrap_or(said.len());
    let short = said[..end].trim().trim_end_matches([',', '.', ':']).trim();
    (if short.is_empty() { said.trim() } else { short }).to_owned()
}

fn author(said: &str) -> Option<String> {
    const NOBODY: [&str; 9] =
        ["unknown", "anonymous", "(anonymous)", "administrator", "admin", "user", "owner", "author", "none"];
    let said = catalogued_author(said);
    let known = said.chars().any(char::is_alphabetic) && !NOBODY.contains(&said.to_lowercase().as_str());
    known.then_some(said)
}

/// The first of the names in a library catalogue's form ("Aristotle; Taylor, A. E. (Alfred Edward), 1869-1945"),
/// where the others are those of translators and editors: without the fuller name in brackets, or the years of a life.
fn catalogued_author(said: &str) -> String {
    let first = said.split(';').map(str::trim).find(|a| !a.is_empty()).unwrap_or("");
    let mut plain = String::new();
    let mut depth = 0;
    for c in first.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let parts: Vec<&str> = plain.split(',').map(str::trim).filter(|p| !p.is_empty() && !p.contains(|c: char| c.is_ascii_digit())).collect();
    let tidy = parts.join(", ");
    if tidy.is_empty() { first.to_owned() } else { tidy }
}

/// The numbers printed on the pages, from the file's page labels.
fn labels(catalog: &Dict<'_>, pages: usize) -> Vec<String> {
    let mut ranges: Vec<(usize, Dict<'_>)> = Vec::new();
    if let Some(root) = catalog.get::<Dict<'_>>("PageLabels") {
        walk(root, "Nums", &mut |nums| {
            let mut pairs = nums.flex_iter();
            while let Some(start) = pairs.next::<Object<'_>>() {
                let Some(how) = pairs.next::<Object<'_>>().and_then(Object::into_dict) else { break };
                if let Some(start) = start.into_i32().and_then(|n| usize::try_from(n).ok()) {
                    ranges.push((start, how));
                }
            }
        });
    }
    ranges.sort_by_key(|(start, _)| *start);
    let mut labels = vec![String::new(); pages];
    for (i, (start, how)) in ranges.iter().enumerate() {
        let end = ranges.get(i + 1).map_or(pages, |(next, _)| *next).min(pages);
        let prefix = how.get::<Bytes<'_>>("P").map(|p| words(p.as_bytes())).unwrap_or_default();
        let style = how.get::<Name<'_>>("S").map(|s| s.as_str().to_owned()).unwrap_or_default();
        let first = how.get::<i32>("St").and_then(|n| u32::try_from(n).ok()).unwrap_or(1).max(1);
        for (page, label) in labels.iter_mut().enumerate().take(end).skip(*start) {
            let number = first.saturating_add((page - start) as u32);
            let shown = match style.as_str() {
                "D" => number.to_string(),
                "r" => roman(number),
                "R" => roman(number).to_uppercase(),
                "a" => letters(number),
                "A" => letters(number).to_uppercase(),
                _ => String::new(),
            };
            *label = format!("{prefix}{shown}");
        }
    }
    labels
}

/// xiv for 14. Numbers no book reaches are written in figures.
fn roman(mut n: u32) -> String {
    const PARTS: [(u32, &str); 13] = [
        (1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"),
        (9, "ix"), (5, "v"), (4, "iv"), (1, "i"),
    ];
    if n > 4999 {
        return n.to_string();
    }
    let mut out = String::new();
    for (worth, sign) in PARTS {
        while n >= worth {
            out.push_str(sign);
            n -= worth;
        }
    }
    out
}

/// a to z, then aa to zz, as PDFs count in letters.
fn letters(n: u32) -> String {
    let (letter, times) = ((n - 1) % 26, (n - 1) / 26 + 1);
    char::from(b'a' + letter as u8).to_string().repeat(times.min(20) as usize)
}

/// Visits every list of entries in a tree of names or numbers.
fn walk<'a>(root: Dict<'a>, key: &str, on: &mut dyn FnMut(Array<'a>)) {
    let mut waiting = vec![root];
    let mut seen = 0;
    while let Some(node) = waiting.pop() {
        seen += 1;
        if seen > MOST {
            return;
        }
        if let Some(entries) = node.get::<Array<'a>>(key) {
            on(entries);
        }
        if let Some(kids) = node.get::<Array<'a>>("Kids") {
            let room = MOST.saturating_sub(waiting.len());
            waiting.extend(kids.filter_iter::<Dict<'a>>().take(room));
        }
    }
}

/// The outline with the pages it points to.
fn contents(pdf: &Pdf, catalog: &Dict<'_>) -> Vec<(u8, String, usize)> {
    let Some(first) = catalog.get::<Dict<'_>>("Outlines").and_then(|o| o.get::<Dict<'_>>("First")) else {
        return Vec::new();
    };
    let place: HashMap<ObjectIdentifier, usize> =
        pdf.pages().iter().enumerate().filter_map(|(i, p)| Some((p.raw().obj_id()?, i))).collect();
    let mut named: HashMap<Vec<u8>, Object<'_>> = HashMap::new();
    if let Some(old) = catalog.get::<Dict<'_>>("Dests") {
        for (name, _) in old.entries().take(MOST) {
            if let Some(to) = old.get::<Object<'_>>(&*name) {
                named.insert(name.as_ref().to_vec(), to);
            }
        }
    }
    if let Some(tree) = catalog.get::<Dict<'_>>("Names").and_then(|n| n.get::<Dict<'_>>("Dests")) {
        walk(tree, "Names", &mut |names| {
            let mut pairs = names.flex_iter();
            while named.len() < MOST {
                let Some(name) = pairs.next::<Object<'_>>() else { break };
                let Some(to) = pairs.next::<Object<'_>>() else { break };
                if let Some(name) = name.into_string() {
                    named.insert(name.as_bytes().to_vec(), to);
                }
            }
        });
    }
    let page_of = |to: Object<'_>| -> Option<usize> {
        let to = match &to {
            Object::String(name) => named.get(name.as_bytes())?.clone(),
            Object::Name(name) => named.get(name.as_ref())?.clone(),
            _ => to,
        };
        let list = match to {
            Object::Dict(d) => d.get::<Array<'_>>("D")?,
            other => other.into_array()?,
        };
        match list.raw_iter().next()? {
            MaybeRef::Ref(page) => place.get(&page.into()).copied(),
            MaybeRef::NotRef(page) => usize::try_from(page.into_i32()?).ok().filter(|p| *p < pdf.pages().len()),
        }
    };
    let mut found: Vec<(u8, String, Option<usize>)> = Vec::new();
    let mut seen: HashSet<ObjectIdentifier> = HashSet::new();
    let mut waiting = vec![(0_usize, first)];
    while let Some((depth, entry)) = waiting.pop() {
        // An entry that was met before would lead around in a circle.
        if found.len() >= MOST || entry.obj_id().is_some_and(|id| !seen.insert(id)) {
            break;
        }
        let name = entry.get::<Bytes<'_>>("Title").map(|t| words(t.as_bytes())).unwrap_or_default();
        let to = entry
            .get::<Object<'_>>("Dest")
            .or_else(|| entry.get::<Dict<'_>>("A").and_then(|a| a.get::<Object<'_>>("D")))
            .and_then(page_of);
        found.push((depth as u8, name, to));
        if let Some(next) = entry.get::<Dict<'_>>("Next") {
            waiting.push((depth, next));
        }
        if depth < DEEPEST
            && let Some(child) = entry.get::<Dict<'_>>("First")
        {
            waiting.push((depth + 1, child));
        }
    }
    // A heading that points nowhere itself ("Part One") goes where the first one under it goes.
    for i in (0..found.len()).rev() {
        if found[i].2.is_none()
            && let Some(below) = found.get(i + 1)
            && below.0 > found[i].0
        {
            found[i].2 = below.2;
        }
    }
    found.into_iter().filter_map(|(depth, name, page)| Some((depth, name, page?))).filter(|(_, n, _)| !n.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_books_write_them() {
        assert_eq!([roman(4), roman(14), roman(199)], ["iv", "xiv", "cxcix"]);
        assert_eq!([letters(1), letters(26), letters(28)], ["a", "z", "bb"]);
    }

    #[test]
    fn names_of_files_are_no_titles() {
        for bad in ["", "untitled", "Microsoft Word - x.doc", "chapter_03", "Document12", "9780198245971", "thesis.DVI"] {
            assert_eq!(title(bad), None, "{bad}");
        }
        for good in ["The Republic", "Catch-22", "1984", "Documents of Vatican II", "Über das Erhabene"] {
            assert_eq!(title(good).as_deref(), Some(good));
        }
    }

    #[test]
    fn catalogue_titles_and_names_are_tidied() {
        let long = "Aristotle on his predecessors; being the first book of his Metaphysics. Translated from the text ed. of \
                    W. Christ with introduction and notes by A.E. Taylor";
        assert_eq!(title(long).as_deref(), Some("Aristotle on his predecessors"));
        assert_eq!(title("The prince : a new translation").as_deref(), Some("The prince"));
        assert_eq!(title("Being and Time").as_deref(), Some("Being and Time"));
        assert_eq!(title("Ethics: Book One").as_deref(), Some("Ethics: Book One"));
        assert_eq!(author("Aristotle; Taylor, A. E. (Alfred Edward), 1869-1945").as_deref(), Some("Aristotle"));
        assert_eq!(author("Taylor, A. E. (Alfred Edward), 1869-1945").as_deref(), Some("Taylor, A. E."));
        assert_eq!(author("Hannah Arendt").as_deref(), Some("Hannah Arendt"));
        assert_eq!(author("Kant, Immanuel, 1724-1804").as_deref(), Some("Kant, Immanuel"));
        assert_eq!(author("Unknown"), None);
    }

    #[test]
    fn the_description_in_the_file_is_read_when_the_old_one_is_empty() {
        let xmp = "<x><dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">Fear &amp; Trembling</rdf:li></rdf:Alt></dc:title></x>";
        assert_eq!(xmp_value(xmp, "dc:title"), "Fear & Trembling");
        assert_eq!(xmp_value(xmp, "dc:creator"), "");
    }

    #[test]
    fn texts_of_the_file_in_any_encoding() {
        assert_eq!(words(&[0xFE, 0xFF, 0, b'G', 0, 0xF6, 0, b'd']), "Göd");
        assert_eq!(words(b"Poincar\xe9 \x84 a"), "Poincaré — a");
    }
}
