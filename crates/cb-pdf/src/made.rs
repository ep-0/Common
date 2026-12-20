//! Small PDFs written here, for trials and tests of what reads them: three pages from the opening of Aristotle's
//! *Metaphysics* (in W. D. Ross's translation), and the same with what can go wrong.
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
        let line = line.replace('\\', "\\\\").replace('(', "\\(").replace(')', "\\)");
        out.push_str(&format!("({line}) Tj T*\n"));
    }
    out + "ET"
}

/// The file. Objects: 1 catalog, 2 pages, 3 the font, 4 title and author, 5 to 8 the contents, 9 the lock (or
/// nothing), then each page and what draws it.
fn write(contents: &[String], lock: &str, trailer: &str) -> Vec<u8> {
    let page = |i: usize| 10 + 2 * i;
    let kids: String = (0..contents.len()).map(|i| format!("{} 0 R ", page(i))).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [0 << /S /D /St 214 >>] >> /Outlines 5 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", contents.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Title (Metaphysics) /Author (Aristotle) >>".to_owned(),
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
