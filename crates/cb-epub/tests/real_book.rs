//! A trial on a real book (CB_REAL_EPUB), not part of the suite: what it gives for title, author, chapters, contents and
//! the places footnotes name.

use std::io::Read;
use std::time::Instant;

fn path() -> String {
    std::env::var("CB_REAL_EPUB").expect("CB_REAL_EPUB")
}

#[test]
#[ignore]
fn real_book() {
    let p = path();
    let t = Instant::now();
    let book = cb_epub::open(std::path::Path::new(&p)).expect("the book is read");
    let opened = t.elapsed();
    let t = Instant::now();
    let book2 = cb_epub::open(std::path::Path::new(&p)).expect("again");
    eprintln!("OPEN: {opened:?} (second {:?})", t.elapsed());
    drop(book2);
    eprintln!("TITLE: {:?}  AUTHOR: {:?}", book.title, book.author);
    let blocks: usize = book.chapters.iter().map(|c| c.blocks.len()).sum();
    let mut words = 0usize;
    let mut chars = 0usize;
    let mut longest = (0usize, 0usize, 0usize);
    for (ci, c) in book.chapters.iter().enumerate() {
        for (bi, b) in c.blocks.iter().enumerate() {
            let t = b.text();
            words += t.split_whitespace().count();
            chars += t.len();
            if t.len() > longest.0 {
                longest = (t.len(), ci, bi);
            }
        }
    }
    eprintln!("CHAPTERS: {}  CONTENTS: {}  BLOCKS: {blocks}  WORDS: {words}  BYTES: {chars}", book.chapters.len(), book.contents.len());
    eprintln!("LONGEST BLOCK: {} bytes at ch {} block {}", longest.0, longest.1, longest.2);
    let empty: Vec<usize> = book.chapters.iter().enumerate().filter(|(_, c)| c.blocks.is_empty()).map(|(i, _)| i).collect();
    eprintln!("EMPTY CHAPTERS: {empty:?}");

    eprintln!("--- CHAPTERS (name, blocks, first block) ---");
    for (i, c) in book.chapters.iter().enumerate() {
        let first = c.blocks.first().map(cb_epub::Block::text).unwrap_or_default();
        let first: String = first.chars().take(70).collect();
        eprintln!("ch {i:3}: {:?} [{} blocks] {first:?}", c.name, c.blocks.len());
    }
    eprintln!("--- CONTENTS ---");
    for e in &book.contents {
        eprintln!("{}{} -> ch {} blk {}", "  ".repeat(e.depth as usize), e.name, e.chapter, e.block);
    }
    let dialogues = ["Republic", "Phaedo", "Symposium", "Laws", "Apology", "Crito", "Timaeus", "Meno", "Gorgias", "Theaetetus", "Phaedrus", "Sophist", "Statesman", "Parmenides", "Philebus", "Critias", "Euthyphro", "Protagoras", "Cratylus"];
    for d in dialogues {
        let found: Vec<_> = book.contents.iter().filter(|e| e.name.contains(d)).map(|e| (e.depth, e.name.clone(), e.chapter, e.block)).collect();
        eprintln!("DIALOGUE {d}: {found:?}");
    }

    // Places for footnotes.
    eprintln!("--- PLACES ---");
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    for (ci, c) in book.chapters.iter().enumerate() {
        for bi in (0..c.blocks.len()).step_by(40.max(c.blocks.len() / 3).max(1)) {
            let place = book.place_name(ci, bi);
            *seen.entry(place.clone()).or_default() += 1;
            if ci % 3 == 0 || c.name.as_deref().is_some_and(|n| n.contains("Republic") || n.contains("Laws") || n.contains("Book")) {
                eprintln!("place(ch {ci}, {bi}) = {place:?}  [chapter {:?}]", c.name);
            }
        }
    }
    let t = Instant::now();
    for (ci, c) in book.chapters.iter().enumerate() {
        let _ = book.place_name(ci, c.blocks.len().saturating_sub(1));
    }
    eprintln!("PLACE_NAME x{} took {:?}", book.chapters.len(), t.elapsed());
    let dup: Vec<_> = seen.iter().filter(|(_, n)| **n > 1).map(|(k, _)| k.clone()).collect();
    eprintln!("PLACE NAMES USED BY MORE THAN ONE SAMPLE: {} e.g. {:?}", dup.len(), dup.iter().take(30).collect::<Vec<_>>());

    // Republic book VII by text: "the den" / "Behold! human beings".
    for needle in ["human beings living in a", "underground den", "Behold"] {
        for (ci, c) in book.chapters.iter().enumerate() {
            if let Some(bi) = c.blocks.iter().position(|b| b.text().contains(needle)) {
                eprintln!("FOUND {needle:?} at ch {ci} blk {bi}: place {:?}", book.place_name(ci, bi));
                break;
            }
        }
    }

    // The place a footnote gives for each line of the contents, halfway through what the line covers.
    eprintln!("--- PLACE OF EACH CONTENTS LINE ---");
    for (ix, e) in book.contents.iter().enumerate() {
        let next = book.contents.get(ix + 1).filter(|n| n.chapter == e.chapter).map_or(book.chapters[e.chapter].blocks.len(), |n| n.block);
        let at = e.block + next.saturating_sub(e.block) / 2;
        eprintln!("{}{} -> ch {} blk {at}: {:?}", "  ".repeat(e.depth as usize), e.name, e.chapter, book.place_name(e.chapter, at));
    }
    // Every place where these words are, with its footnote.
    for needle in ["underground den", "Behold! human beings", "nurture and education"] {
        for (ci, c) in book.chapters.iter().enumerate() {
            for (bi, _) in c.blocks.iter().enumerate().filter(|(_, b)| b.text().contains(needle)) {
                eprintln!("WORDS {needle:?} at ch {ci} blk {bi}: place {:?}", book.place_name(ci, bi));
            }
        }
    }
    for unseen in ['\u{feff}', '\u{2060}', '\u{200b}', '\u{ad}'] {
        let text: usize = book.chapters.iter().flat_map(|c| &c.blocks).map(|b| b.text().matches(unseen).count()).sum();
        let names: usize = book.contents.iter().map(|e| e.name.matches(unseen).count()).sum();
        eprintln!("UNSEEN U+{:04X}: {text} in the text, {names} in the contents", unseen as u32);
    }
    let behold = book.chapters.iter().flat_map(|c| &c.blocks).map(cb_epub::Block::text).find(|t| t.contains("unenlightened:"));
    eprintln!("UNENLIGHTENED: {:?}", behold.map(|t| t.split("unenlightened:").nth(1).unwrap_or_default().chars().take(12).collect::<String>()));
    let name_bytes: usize = book.contents.iter().map(|e| e.name.len()).sum();
    let longest = book.contents.iter().map(|e| e.name.len()).max().unwrap_or(0);
    eprintln!("CONTENTS NAMES: {name_bytes} bytes, longest {longest}");

    // The spine against the chapters.
    let f = std::fs::File::open(&p).unwrap();
    let mut zip = zip::ZipArchive::new(f).unwrap();
    let mut container = String::new();
    zip.by_name("META-INF/container.xml").unwrap().read_to_string(&mut container).unwrap();
    let cdoc = roxmltree::Document::parse(&container).unwrap();
    let opf_path = cdoc.descendants().find(|n| n.tag_name().name() == "rootfile").unwrap().attribute("full-path").unwrap().to_owned();
    let mut opf = String::new();
    zip.by_name(&opf_path).unwrap().read_to_string(&mut opf).unwrap();
    let odoc = roxmltree::Document::parse(&opf).unwrap();
    let base = opf_path.rsplit_once('/').map(|(b, _)| format!("{b}/")).unwrap_or_default();
    let items: std::collections::HashMap<String, (String, String)> = odoc
        .descendants()
        .filter(|n| n.tag_name().name() == "item")
        .map(|n| (n.attribute("id").unwrap().to_owned(), (n.attribute("href").unwrap().to_owned(), n.attribute("media-type").unwrap_or("").to_owned())))
        .collect();
    let spine: Vec<_> = odoc.descendants().filter(|n| n.tag_name().name() == "itemref").map(|n| (n.attribute("idref").unwrap().to_owned(), n.attribute("linear").map(str::to_owned))).collect();
    eprintln!("SPINE: {} items", spine.len());
    let mut total_text = 0usize;
    for (i, (id, linear)) in spine.iter().enumerate() {
        let (href, media) = &items[id];
        let mut s = String::new();
        let size = zip.by_name(&format!("{base}{href}")).map(|mut f| { let _ = f.read_to_string(&mut s); s.len() }).unwrap_or(0);
        // A rough count of words in the page, tags taken out.
        let mut out = String::new();
        let mut inside = false;
        for ch in s.chars() {
            match ch { '<' => inside = true, '>' => { inside = false; out.push(' ') } _ if !inside => out.push(ch), _ => {} }
        }
        let w = out.split_whitespace().count();
        total_text += w;
        eprintln!("spine {i:3}: {href} {media} linear={linear:?} bytes={size} roughwords={w}");
    }
    eprintln!("SPINE ROUGH WORDS (incl. head/title text): {total_text}  vs BOOK WORDS {words}");
}
