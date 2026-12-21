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
        // The title as the file gives it: its catalogue description may say who translated or edited the book.
        let titles = [said.title.as_deref().map(words).unwrap_or_default(), xmp_value(&xmp, "dc:title")];
        let told = titles.into_iter().find(|t| title(t).is_some()).unwrap_or_default();
        let title = title(&told);
        let author = said
            .author
            .as_deref()
            .and_then(|b| author(&words(b), &told))
            .or_else(|| author(&xmp_value(&xmp, "dc:creator"), &told));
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
/// his Metaphysics. Translated from ..."), up to where its long description begins: the first ' : ', or a ';' where
/// what follows says what was done to the book, or who wrote it ("; by Karl Marx and Frederick Engels"). Another ';'
/// goes on with another work ("Fear and Trembling; Repetition"), and stays.
fn catalogued_title(said: &str) -> String {
    let describes = |part: &str| catalogue_matter(part) || part.trim_start().to_lowercase().starts_with("by ");
    let described = said.match_indices(';').map(|(i, _)| i).find(|i| describes(said[i + 1..].split(';').next().unwrap_or("")));
    let end = [described, said.find(" : ")].into_iter().flatten().min().unwrap_or(said.len());
    let short = said[..end].trim().trim_end_matches([',', '.', ':']).trim();
    (if short.is_empty() { said.trim() } else { short }).to_owned()
}

/// Whether a part of a catalogue's title or of its names says what was done to the book, or by whom, rather than naming
/// a work or an author (as `done_at`).
fn catalogue_matter(part: &str) -> bool {
    done_at(part).is_some()
}

/// Where a part of a catalogue's title or of its names first says what was done to the book, or by whom ("Translated
/// from the text ...", "done into English prose by ...", "with an introduction by ...", "Jowett, Benjamin, 1817-1893,
/// tr."): the place in it of the word that begins to say so. Introductions, notes and versions count only with "by" or
/// "with": "The Double; Notes from Underground" names two works. "Done" and "rendered" count only before "into".
/// "Ed." with a capital may be a name, and is not taken for "edited".
fn done_at(part: &str) -> Option<usize> {
    const DONE: &[&str] = &[
        "translated", "translator", "translators", "translation", "translations", "edited", "editor", "editors", "illustrated",
        "illustrator", "illustrators", "illustrations", "compiled", "compiler", "compilers", "annotated", "annotations",
        "englished", "revised", "abridged",
    ];
    const SHORT: &[&str] = &["tr.", "trans.", "ed.", "eds.", "comp.", "ill.", "illus.", "introd."];
    const ADDED: &[&str] =
        &["introduction", "introductions", "notes", "commentary", "commentaries", "preface", "foreword", "version"];
    let words = catalogue_words(part);
    let low: Vec<String> = words.iter().map(|(_, w)| w.trim_end_matches('.').to_lowercase()).collect();
    let by = low.iter().any(|w| w == "by" || w == "with");
    let says = |i: usize| {
        let (word, low_word) = (words[i].1, low[i].as_str());
        let next = low.get(i + 1).map(String::as_str);
        (word != "Ed." && SHORT.contains(&word.to_lowercase().as_str()))
            || DONE.contains(&low_word)
            || (matches!(low_word, "done" | "rendered") && next == Some("into"))
            || (by && ADDED.contains(&low_word))
    };
    (0..words.len()).find(|i| says(*i)).map(|i| words[i].0)
}

/// The words of a catalogue's text, each with its place in it: commas, brackets, colons and ';' part words too.
fn catalogue_words(text: &str) -> Vec<(usize, &str)> {
    let apart = |c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '[' | ']' | ':' | ';');
    let mut words = Vec::new();
    let mut begun: Option<usize> = None;
    // A space after the last character ends the last word.
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (begun, apart(c)) {
            (Some(from), true) => {
                words.push((from, &text[from..i]));
                begun = None;
            }
            (None, false) => begun = Some(i),
            _ => {}
        }
    }
    words
}

/// The author, from what the file says, beside the title as it gives it (which may say who translated the book).
fn author(said: &str, title: &str) -> Option<String> {
    const NOBODY: [&str; 9] =
        ["unknown", "anonymous", "(anonymous)", "administrator", "admin", "user", "owner", "author", "none"];
    let said = catalogued_author(said, title);
    let known = said.chars().any(char::is_alphabetic) && !NOBODY.contains(&said.to_lowercase().as_str());
    known.then_some(said)
}

/// The names in a library catalogue's form ("Marx, Karl, 1818-1883; Engels, Friedrich, 1820-1895"), each without the
/// fuller name in brackets or the years of a life. A catalogue lists translators and editors with the authors, so a
/// name given with what the person did ("Jowett, Benjamin, 1817-1893, tr.") is left out, and so is a later name that
/// the title's own description gives after what was done ("Aristotle; Taylor, A. E." where the title ends "with
/// introduction and notes by A.E. Taylor"), unless the title names it before, as an author's ("by Karl Marx and
/// Frederick Engels. Authorized English translation, edited and annotated by Frederick Engels"). When no name would be
/// left, the first is. One name stays as the catalogue gives it ("Kant, Immanuel"); several are each written as they
/// are said and joined by "and" ("Karl Marx and Friedrich Engels"): a comma between them would make the footnote take
/// them for one name ("Marx, Karl and Engels" as surname and given name).
fn catalogued_author(said: &str, title: &str) -> String {
    let names: Vec<&str> = said.split(';').map(str::trim).filter(|a| !a.is_empty()).collect();
    // Where the title's description (after the title itself, from the first ';' or ' : ') first says what was done to
    // the book. " : " is put as " ; ", of the same length, so the places are the title's.
    let marked = title.replace(" : ", " ; ");
    let starts = std::iter::once(0).chain(marked.match_indices(';').map(|(i, _)| i + 1));
    let done = starts.zip(marked.split(';')).skip(1).find_map(|(from, part)| Some(from + done_at(part)?));
    let (before, after) = title.split_at(done.unwrap_or(title.len()));
    let names_in = |text: &str, surname: &str| text.split(|c: char| !c.is_alphabetic()).any(|w| !w.is_empty() && w.to_lowercase() == surname);
    let done_by = |name: &str| {
        let surname = surname(name);
        !surname.is_empty() && names_in(after, surname.as_str()) && !names_in(before, surname.as_str())
    };
    let kept = names.iter().enumerate().filter(|(i, n)| !catalogue_matter(n) && (*i == 0 || !done_by(n)));
    let mut kept: Vec<String> = kept.map(|(_, n)| plain_name(n)).collect();
    if kept.is_empty() {
        kept.extend(names.first().map(|n| plain_name(n)));
    }
    match kept.as_slice() {
        [one] => one.clone(),
        several => several.iter().map(|n| said_name(n)).collect::<Vec<_>>().join(" and "),
    }
}

/// A name in a catalogue's form as it is said: "Marx, Karl" is "Karl Marx", and "King, Martin Luther, Jr." is
/// "Martin Luther King Jr.". A name without a comma is as it is.
fn said_name(name: &str) -> String {
    let parts: Vec<&str> = name.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [family, given, rest @ ..] => {
            let mut said = vec![*given, *family];
            said.extend_from_slice(rest);
            said.join(" ")
        }
        _ => name.to_owned(),
    }
}

/// A name without the fuller name in brackets, or the years of a life ("Taylor, A. E. (Alfred Edward), 1869-1945").
fn plain_name(name: &str) -> String {
    let mut plain = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let parts: Vec<&str> = plain.split(',').map(str::trim).filter(|p| !p.is_empty() && !p.contains(|c: char| c.is_ascii_digit())).collect();
    let tidy = parts.join(", ");
    if tidy.is_empty() { name.to_owned() } else { tidy }
}

/// The surname of a name as a catalogue gives it ("Taylor, A. E.") or as it is said ("A. E. Taylor"), in small letters.
fn surname(name: &str) -> String {
    let name = name.split(['(', '[']).next().unwrap_or(name);
    let family = if name.contains(',') { name.split(',').next().unwrap_or("") } else { name };
    family.rsplit(|c: char| !c.is_alphabetic()).find(|w| !w.is_empty()).unwrap_or("").to_lowercase()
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

    /// The author, as a file that gives no title names it.
    fn author(said: &str) -> Option<String> {
        super::author(said, "")
    }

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
        // The trial's book: its title's description says Taylor translated it, so he is no author of it.
        let taylor = "Aristotle; Taylor, A. E. (Alfred Edward), 1869-1945";
        assert_eq!(super::author(taylor, long).as_deref(), Some("Aristotle"));
        assert_eq!(author("Taylor, A. E. (Alfred Edward), 1869-1945").as_deref(), Some("Taylor, A. E."));
        assert_eq!(author("Hannah Arendt").as_deref(), Some("Hannah Arendt"));
        assert_eq!(author("Kant, Immanuel, 1724-1804").as_deref(), Some("Kant, Immanuel"));
        assert_eq!(author("Unknown"), None);
    }

    #[test]
    fn several_authors_and_several_works_in_a_catalogue_stay() {
        // Several names are each written as they are said, with no comma between them that would make them one name.
        assert_eq!(author("Marx, Karl, 1818-1883; Engels, Friedrich, 1820-1895").as_deref(), Some("Karl Marx and Friedrich Engels"));
        let three = "Adorno, Theodor W., 1903-1969; Horkheimer, Max, 1895-1973; Jephcott, Edmund, translator";
        assert_eq!(author(three).as_deref(), Some("Theodor W. Adorno and Max Horkheimer"));
        assert_eq!(author("Plato; Jowett, Benjamin, 1817-1893, tr.").as_deref(), Some("Plato"));
        assert_eq!(author("Hong, Howard V., ed.; Kierkegaard, Soren, 1813-1855").as_deref(), Some("Kierkegaard, Soren"));
        // Without a title that says otherwise, a name is not taken out on a guess.
        assert_eq!(author("Aristotle; Taylor, A. E. (Alfred Edward), 1869-1945").as_deref(), Some("Aristotle and A. E. Taylor"));
        assert_eq!(author("Hegel; Marx; Engels").as_deref(), Some("Hegel and Marx and Engels"));
        // A name the title's description gives only as an author's stays.
        let manifesto = "Manifesto of the Communist Party; by Karl Marx and Frederick Engels";
        assert_eq!(super::author("Marx, Karl; Engels, Friedrich", manifesto).as_deref(), Some("Karl Marx and Friedrich Engels"));
        assert_eq!(title(manifesto).as_deref(), Some("Manifesto of the Communist Party"));
        assert_eq!(title("Fear and Trembling; Repetition").as_deref(), Some("Fear and Trembling; Repetition"));
        assert_eq!(title("The Double; Notes from Underground").as_deref(), Some("The Double; Notes from Underground"));
        assert_eq!(title("Hamlet; edited with notes by A. W. Verity").as_deref(), Some("Hamlet"));
        let two = "Fear and Trembling; Repetition; translated with introduction and notes by Howard V. Hong";
        assert_eq!(title(two).as_deref(), Some("Fear and Trembling; Repetition"));
        let hongs = "Kierkegaard, Soren, 1813-1855; Hong, Howard V.; Hong, Edna H.";
        assert_eq!(super::author(hongs, two).as_deref(), Some("Kierkegaard, Soren"));
    }

    #[test]
    fn translators_named_in_the_title_are_no_authors_but_authors_named_there_are() {
        // Translators the catalogue lists without saying what they did, whom the title names after "done into English".
        let odyssey = "The Odyssey of Homer; done into English prose by S. H. Butcher and A. Lang";
        let names = "Homer; Butcher, S. H. (Samuel Henry), 1850-1910; Lang, Andrew, 1844-1912";
        assert_eq!(title(odyssey).as_deref(), Some("The Odyssey of Homer"));
        assert_eq!(super::author(names, odyssey).as_deref(), Some("Homer"));
        for done in ["rendered into English verse by A. Lang", "Englished by A. Lang", "an English version by A. Lang", "annotated by A. Lang"] {
            let told = format!("The Odyssey of Homer; {done}");
            assert_eq!(title(&told).as_deref(), Some("The Odyssey of Homer"), "{done}");
            assert_eq!(super::author("Homer; Lang, Andrew, 1844-1912", &told).as_deref(), Some("Homer"), "{done}");
        }
        // One who wrote the book and edited this edition of it: the title names him as an author before it says so.
        let manifesto = "Manifesto of the Communist Party; by Karl Marx and Frederick Engels. Authorized English translation, \
                         edited and annotated by Frederick Engels";
        let names = "Marx, Karl, 1818-1883; Engels, Friedrich, 1820-1895";
        assert_eq!(super::author(names, manifesto).as_deref(), Some("Karl Marx and Friedrich Engels"));
        assert_eq!(title(manifesto).as_deref(), Some("Manifesto of the Communist Party"));
        // A translator the title names is no author; a co-author it does not name stays.
        let dialectic = "Dialectic of Enlightenment; translated by John Cumming";
        let names = "Horkheimer, Max, 1895-1973; Adorno, Theodor W., 1903-1969; Cumming, John";
        assert_eq!(super::author(names, dialectic).as_deref(), Some("Max Horkheimer and Theodor W. Adorno"));
        // "Done" or "rendered" not before "into" says nothing of what was done to the book.
        assert_eq!(title("Things Done; Things Rendered").as_deref(), Some("Things Done; Things Rendered"));
        assert_eq!(said_name("King, Martin Luther, Jr."), "Martin Luther King Jr.");
        assert_eq!(said_name("Homer"), "Homer");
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
