//! Small PDFs written here, for trials and tests of what reads them: three pages from the opening of Aristotle's
//! *Metaphysics* (in W. D. Ross's translation), and the same with what can go wrong. Two more have the numbers of
//! the classical editions in their margins: Plato's *Republic* (in Jowett's translation) with Stephanus's, and a
//! later part of the *Metaphysics* with Bekker's.
//!
//! The pages are 420 by 595 points and set in Courier at 10 points, so every letter is 6 points wide. The lines are
//! 18 points apart; the first one's letters stand from 50 points in, and their boxes from about 62 points down.

/// The words of the pages, a line of the page in each line.
pub const PAGES: [&str; 3] = [
    "All men by nature desire to know.\nAn indication of this is the delight we take\nin our senses; for even apart from their\nusefulness they are loved for themselves.",
    "Wisdom is knowledge about certain\nprinciples and causes. Since we are seeking\nthis knowledge, we must inquire of what kind\nare the causes and the principles.",
    "For it is owing to their wonder that men\nboth now begin and at first began\nto philosophize.",
];

/// Where the first letter of a page begins, from the left edge.
pub const LEFT: f32 = 50.0;
/// How far one line is under the one before, and one letter right of the one before.
pub const LINE: f32 = 18.0;
pub const WIDE: f32 = 6.0;
/// The first line's baseline, from the top.
const BASE: f32 = 70.0;
const SIZE: (f32, f32) = (420.0, 595.0);

/// The book: its pages numbered from 214 as printed, its title and author, and contents of a part with two chapters.
pub fn metaphysics() -> Vec<u8> {
    write(&PAGES.map(lines), "", "")
}

/// The opening of the allegory of the cave, with Stephanus's pages and parts in the left margin: 514a to 514d on the
/// first page, 514e to 515b on the second.
pub fn republic() -> Vec<u8> {
    let first = [
        "And now, I said, let me show in a figure how",
        "far our nature is enlightened or unenlightened:",
        "Behold! human beings living in an underground",
        "den, which has a mouth open towards the light",
        "and reaching all along the den; here they have",
        "been from their childhood, and have their legs",
        "and necks chained so that they cannot move, and",
        "can only see before them, being prevented by",
        "the chains from turning round their heads.",
        "Above and behind them a fire is blazing at a",
        "distance, and between the fire and the",
        "prisoners there is a raised way; and you will",
        "see, if you look, a low wall built along the",
        "way, like the screen which marionette players",
        "have in front of them, over which they show",
        "the puppets.",
    ];
    let second = [
        "I see.",
        "And do you see, I said, men passing along the",
        "wall carrying all sorts of vessels, and",
        "statues and figures of animals made of wood",
        "and stone and various materials, which appear",
        "over the wall? Some of them are talking,",
        "others silent.",
        "You have shown me a strange image, and they",
        "are strange prisoners.",
        "Like ourselves, I replied; and they see only",
        "their own shadows, or the shadows of one",
        "another, which the fire throws on the opposite",
        "wall of the cave?",
        "True, he said; how could they see anything",
        "but the shadows if they were never allowed to",
        "move their heads?",
    ];
    let pages = [
        beside(&first, &[(0, "514"), (4, "b"), (8, "c"), (12, "d")], 14.0),
        beside(&second, &[(3, "e"), (9, "515"), (13, "b")], 14.0),
    ];
    write_as(&pages, "", "", "<< /Title (Republic) /Author (Plato) >>")
}

/// The beginning of book Zeta of the *Metaphysics*, with Bekker's page, column and every fifth line in the right
/// margin: 1028a10 to 1028b3 on the first page, 1028b4 to 1028b17 on the second.
pub fn bekker() -> Vec<u8> {
    let first = [
        "There are several senses in which a thing",
        "may be said to 'be', as we pointed out",
        "previously in our book on the various senses",
        "of words; for in one sense the 'being' meant",
        "is 'what a thing is' or a 'this', and in",
        "another sense it means a quality or quantity",
        "or one of the other things that are",
        "predicated as these are. While 'being' has",
        "all these senses, obviously that which 'is'",
        "primarily is the 'what', which indicates the",
        "substance of the thing. For when we say of",
        "what quality a thing is, we say that it is",
        "good or bad, not that it is three cubits long",
        "or that it is a man; but when we say what it",
        "is, we do not say 'white' or 'hot' or 'three",
        "cubits long', but 'a man' or 'a god'.",
        "And all other things are said to be because",
        "they are, some of them, quantities of that",
        "which is in this primary sense, others",
        "qualities of it, others affections of it, and",
    ];
    let second = [
        "others some other determination of it.",
        "And so one might even raise the question",
        "whether the words 'to walk', 'to be healthy',",
        "'to sit' imply that each of these things is",
        "existent, and similarly in any other case of",
        "this sort; for none of them is either",
        "self-subsistent or capable of being separated",
        "from substance, but rather, if anything, it is",
        "that which walks or sits or is healthy that",
        "is an existent thing. Now these are seen to be",
        "more real because there is something definite",
        "underlying them; and this is the substance or",
        "individual, which is implied in such a",
        "predicate; for we never use the word 'good'",
    ];
    let pages = [
        beside(&first, &[(0, "1028a10"), (5, "15"), (10, "20"), (15, "25"), (17, "1028b")], 362.0),
        beside(&second, &[(1, "5"), (6, "10"), (11, "15")], 362.0),
    ];
    write_as(&pages, "", "", "<< /Title (Metaphysics) /Author (Aristotle) >>")
}

/// A book of pages with numbers in the margin: for each page its lines, and the line each number stands at and what it
/// says; `x` is where the numbers begin, from the left edge.
pub fn margined(pages: &[(&[&str], &[(usize, &str)])], x: f32) -> Vec<u8> {
    let pages: Vec<String> = pages.iter().map(|(lines, margin)| beside(lines, margin, x)).collect();
    write_as(&pages, "", "", "<< /Title (Republic) /Author (Plato) >>")
}

/// Two pages of a printed book: a running head and the page's number at the top, the text, and below it a note in
/// smaller type and the number. The last line of the first page ends in a word divided by a hyphen ("funda-"), which
/// the second page goes on with.
pub fn with_notes() -> Vec<u8> {
    let at = |x: f32, top: f32, size: f32, words: &str| {
        format!("BT /F1 {size} Tf {x} {} Td ({}) Tj ET\n", SIZE.1 - top, escaped(words))
    };
    let head = "ARISTOTLE ON HIS PREDECESSORS.";
    let first = [
        at(100.0, 40.0, 10.0, head),
        at(LEFT, BASE, 10.0, "All mankind have an instinctive desire of"),
        at(LEFT, BASE + LINE, 10.0, "knowledge. This is shown by the delight"),
        at(LEFT, BASE + 2.0 * LINE, 10.0, "we take in our senses, which are loved"),
        at(LEFT, BASE + 3.0 * LINE, 10.0, "both as to what its funda-"),
        at(LEFT, BASE + 5.0 * LINE, 7.0, "1 i. e., The heavenly bodies, as below."),
        at(200.0, BASE + 6.0 * LINE, 7.0, "24"),
    ];
    let second = [
        at(LEFT, 40.0, 10.0, "25"),
        at(100.0, 40.0, 10.0, head),
        at(LEFT, BASE, 10.0, "mental character is the same in all"),
        at(LEFT, BASE + LINE, 10.0, "and the rest of the page goes on."),
    ];
    write(&[first.concat(), second.concat()], "", "")
}

/// The leaves before a scanned book's text: a cloth cover (dark red, its title small in gold), a blank leaf with a
/// speck on it, and the first page of text.
pub fn covers() -> Vec<u8> {
    let cover = "0.45 0.08 0.1 rg 0 0 420 595 re f 0.8 0.65 0.3 rg 160 420 100 8 re f".to_owned();
    let blank = "0.3 g 200 300 2 2 re f".to_owned();
    write(&[cover, blank, lines(PAGES[0])], "", "")
}

/// A page whose hidden words are drawn as a scan's are, each where it stands, with wide spaces between some: a running
/// head of three parts and the page's number, three lines of text in larger type, and in the type of the head and of the
/// notes, a note's line with "of" set apart; then a line with a space where "of" stands, and the word drawn over the
/// space, squeezed.
pub fn drawn_apart() -> Vec<u8> {
    let at = |x: f32, top: f32, size: f32, words: &str| {
        format!("BT /F1 {size} Tf {x} {} Td ({}) Tj ET\n", SIZE.1 - top, escaped(words))
    };
    let mut page = [
        at(44.0, 40.0, 10.0, "70"),
        at(69.0, 40.0, 10.0, "ARISTOTLE"),
        at(133.0, 40.0, 10.0, "ON"),
        at(155.0, 40.0, 10.0, "HIS PREDECESSORS."),
        at(LEFT, 70.0, 12.0, "of mere experience, thus implying that"),
        at(LEFT, 88.0, 12.0, "is rather to be ascribed to men in all"),
        at(LEFT, 106.0, 12.0, "proportion to their knowledge. This is"),
        at(LEFT, 124.0, 12.0, "because the former class know the reason"),
        at(LEFT, 142.0, 12.0, "for the thing; the latter not. Persons of"),
        at(LEFT, 160.0, 12.0, "mere experience know the that, but not why"),
        at(LEFT, 190.0, 10.0, "2 The remainder"),
        at(LEFT + 15.0 * WIDE + 10.0, 190.0, 10.0, "of"),
        at(LEFT + 17.0 * WIDE + 20.0, 190.0, 10.0, "the sentence, which is not commented"),
        at(LEFT, 208.0, 10.0, "The remainder the sentence, which is not"),
        format!("BT /F1 10 Tf 30 Tz {} {} Td (of) Tj ET\n", LEFT + 13.0 * WIDE + 0.6, SIZE.1 - 208.0),
        at(LEFT, 226.0, 10.0, "upon by Alexander."),
    ]
    .concat();
    page.pop();
    write(&[page], "", "")
}

/// The same book, but it needs a password.
pub fn locked() -> Vec<u8> {
    // The empty password does not give these keys, so the file cannot be opened without the right one.
    let lock = "<< /Filter /Standard /V 1 /R 2 /P -44 /O <0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF> \
                /U <FEDCBA9876543210FEDCBA9876543210FEDCBA9876543210FEDCBA9876543210> >>";
    write(&PAGES.map(lines), lock, "/ID [<00112233445566778899AABBCCDDEEFF> <00112233445566778899AABBCCDDEEFF>]")
}

/// Three pages that are pictures only, as a scanned book without its words.
pub fn pictures() -> Vec<u8> {
    write(&["0.6 g 50 300 320 220 re f".to_owned(), "0.4 g 50 200 320 320 re f".to_owned(), "0.5 g 80 260 260 260 re f".to_owned()], "", "")
}

/// What draws the lines of a page.
fn lines(page: &str) -> String {
    let mut out = format!("BT /F1 10 Tf {LINE} TL {LEFT} {} Td\n", SIZE.1 - BASE);
    for line in page.lines() {
        out.push_str(&format!("({}) Tj T*\n", escaped(line)));
    }
    out + "ET"
}

/// Words as a PDF string, between its brackets.
fn escaped(words: &str) -> String {
    words.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)")
}

/// What draws the lines of a page where `lines` would, each on its own, and beside some of them a number in the
/// margin: the line it stands at, and what it says. `x` is where the margin's numbers begin, from the left edge.
fn beside(page: &[&str], margin: &[(usize, &str)], x: f32) -> String {
    let at = |left: f32, line: usize, words: &str| {
        format!("BT /F1 10 Tf {left} {} Td ({}) Tj ET\n", SIZE.1 - BASE - line as f32 * LINE, escaped(words))
    };
    let text = page.iter().enumerate().map(|(i, words)| at(LEFT, i, words));
    let numbers = margin.iter().map(|(i, words)| at(x, *i, words));
    text.chain(numbers).collect()
}

/// The file. Objects: 1 catalog, 2 pages, 3 the font, 4 title and author, 5 to 8 the contents, 9 the lock (or
/// nothing), then each page and what draws it.
fn write(contents: &[String], lock: &str, trailer: &str) -> Vec<u8> {
    write_as(contents, lock, trailer, "<< /Title (Metaphysics) /Author (Aristotle) >>")
}

/// The same, with what the file says about itself (its title and author) given.
fn write_as(contents: &[String], lock: &str, trailer: &str, about: &str) -> Vec<u8> {
    let page = |i: usize| 10 + 2 * i;
    let kids: String = (0..contents.len()).map(|i| format!("{} 0 R ", page(i))).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /D /St 214 >>] >> /Outlines 5 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", contents.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>".to_owned(),
        about.to_owned(),
        "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 3 >>".to_owned(),
        format!("<< /Title (Book Alpha) /Parent 5 0 R /Dest [{} 0 R /Fit] /First 7 0 R /Last 8 0 R /Count 2 >>", page(0)),
        format!("<< /Title (Wisdom) /Parent 6 0 R /Dest [{} 0 R /Fit] /Next 8 0 R >>", page(1.min(contents.len() - 1))),
        format!("<< /Title (Wonder) /Parent 6 0 R /Dest [{} 0 R /Fit] /Prev 7 0 R >>", page(2.min(contents.len() - 1))),
        if lock.is_empty() { "null".to_owned() } else { lock.to_owned() },
    ];
    for (i, content) in contents.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>",
            SIZE.0,
            SIZE.1,
            page(i) + 1
        ));
        objects.push(format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()));
    }
    let lock = if lock.is_empty() { String::new() } else { "/Encrypt 9 0 R ".to_owned() };
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        places.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).into_bytes());
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    for place in places {
        out.extend(format!("{place:010} 00000 n \n").into_bytes());
    }
    let size = objects.len() + 1;
    out.extend(
        format!("trailer\n<< /Size {size} /Root 1 0 R /Info 4 0 R {lock}{trailer} >>\nstartxref\n{start}\n%%EOF\n").into_bytes(),
    );
    out
}

#[cfg(test)]
mod tests {
    use crate::{Book, PdfError};

    #[test]
    fn the_made_book_reads_as_it_is_laid_out() {
        let book = Book::from_bytes(super::metaphysics()).expect("it opens");
        assert_eq!((book.pages(), book.label(0), book.label(1)), (3, "214".to_owned(), "215".to_owned()));
        assert_eq!((book.title().as_deref(), book.author().as_deref()), (Some("Metaphysics"), Some("Aristotle")));
        assert_eq!(book.contents().len(), 3);
        let text = book.text(0);
        assert!(text.text.starts_with("All men by nature desire to know."), "{:?}", text.text);
        // The fifth letter of the second line ("n" of "An", then " ", "i"): its box holds the place the tests point at.
        let (x, y) = (super::LEFT + 3.0 * super::WIDE + 0.5, 66.0 + super::LINE);
        let at = text.at(x, y).expect("a place");
        assert!(text.text[at..].starts_with("indication") || text.text[..at].ends_with("An "), "{at}");
    }

    #[test]
    fn the_locked_book_needs_its_password() {
        assert!(matches!(Book::from_bytes(super::locked()), Err(PdfError::Locked)));
    }

    #[test]
    fn the_pictures_have_no_words() {
        let book = Book::from_bytes(super::pictures()).expect("it opens");
        assert_eq!(book.pages(), 3);
        assert!(book.text(0).text.trim().is_empty());
    }
}

/// The same book as it comes from a scanner: each page only a picture (drawn here at 300 dots to the inch, in shades of
/// grey, compressed), without its words. Its pages are numbered from 214 too, and it has its title and author.
pub fn scanned() -> Vec<u8> {
    use std::io::Write as _;
    let Ok(book) = crate::Book::from_bytes(metaphysics()) else { return Vec::new() };
    let pictures = (0..book.pages()).map(|page| {
        let drawn = book.draw(page, 300. / 72.);
        // Grey from the green, which is as good as any on a page of black and white.
        let grey: Vec<u8> = drawn.bgra.chunks_exact(4).map(|p| p[1]).collect();
        let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        let packed = packed.write_all(&grey).and_then(|()| packed.finish()).unwrap_or_default();
        (drawn.width, drawn.height, packed)
    });
    let mut objects: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /D /St 214 >>] >> >>".to_vec(),
        Vec::new(),
        b"<< /Title (Metaphysics) /Author (Aristotle) >>".to_vec(),
    ];
    let mut kids = String::new();
    for (width, height, packed) in pictures {
        let at = objects.len() + 1;
        kids.push_str(&format!("{at} 0 R "));
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Contents {} 0 R /Resources << /XObject << /Im0 {} 0 R >> >> >>",
                SIZE.0,
                SIZE.1,
                at + 1,
                at + 2
            )
            .into_bytes(),
        );
        let draw = format!("q {} 0 0 {} 0 0 cm /Im0 Do Q", SIZE.0, SIZE.1);
        objects.push(format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).into_bytes());
        let mut image = format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 \
             /Filter /FlateDecode /Length {} >>\nstream\n",
            packed.len()
        )
        .into_bytes();
        image.extend(packed);
        image.extend(b"\nendstream");
        objects.push(image);
    }
    let pages = objects.len().saturating_sub(3) / 3;
    objects[1] = format!("<< /Type /Pages /Kids [{kids}] /Count {pages} >>").into_bytes();
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        places.push(out.len());
        out.extend(format!("{} 0 obj\n", i + 1).into_bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).into_bytes());
    for place in places {
        out.extend(format!("{place:010} 00000 n \n").into_bytes());
    }
    let size = objects.len() + 1;
    out.extend(format!("trailer\n<< /Size {size} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{start}\n%%EOF\n").into_bytes());
    out
}

#[cfg(test)]
mod scanned_tests {
    use crate::Book;

    #[test]
    fn the_scanned_book_is_pictures_of_its_pages() {
        let book = Book::from_bytes(super::scanned()).expect("it opens");
        assert_eq!((book.pages(), book.label(0), book.size(0)), (3, "214".to_owned(), (420., 595.)));
        assert!(book.text(0).text.trim().is_empty(), "it has no words");
        // Something dark stands where the first line is drawn, and nothing at the foot of the page.
        let drawn = book.draw(0, 1.);
        let dark = |x0: usize, y0: usize, x1: usize, y1: usize| {
            (y0..y1).any(|y| (x0..x1).any(|x| drawn.bgra[(y * drawn.width as usize + x) * 4 + 1] < 128))
        };
        assert!(dark(50, 60, 250, 72));
        assert!(!dark(50, 500, 370, 590));
    }
}
