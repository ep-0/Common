//! Reading small PDFs that are written here by hand.

use std::time::Instant;

use cb_pdf::{Book, PageText, PdfError, find};

/// A PDF from its objects, numbered from 1; the first is the catalog. `trailer` is added to the trailer.
fn pdf(objects: &[String], trailer: &str) -> Vec<u8> {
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
    out.extend(format!("trailer\n<< /Size {size} /Root 1 0 R {trailer} >>\nstartxref\n{start}\n%%EOF\n").into_bytes());
    out
}

fn stream(content: &str) -> String {
    format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len())
}

/// A file with these pages, 400 by 600 points, set in Helvetica (F1) and Times (F2). Objects: 1 catalog, 2 pages,
/// 3 and 4 fonts, then for each page the page and its content.
fn pages(contents: &[&str], on_page: &str, on_catalog: &str, more: &[&str], trailer: &str) -> Vec<u8> {
    let kids: String = (0..contents.len()).map(|i| format!("{} 0 R ", 5 + 2 * i)).collect();
    let font = |name: &str| format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>");
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {on_catalog} >>"),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", contents.len()),
        font("Helvetica"),
        font("Times-Roman"),
    ];
    for (i, content) in contents.iter().enumerate() {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600] /Contents {} 0 R {on_page} /Resources << /Font << /F1 3 0 R /F2 \
             4 0 R >> >> >>",
            6 + 2 * i
        ));
        objects.push(stream(content));
    }
    objects.extend(more.iter().map(|o| (*o).to_owned()));
    pdf(&objects, trailer)
}

/// Lines of type at a place, each 12 points under the one before.
fn set(x: f32, y: f32, size: f32, lines: &[&str]) -> String {
    let mut out = format!("BT /F2 {size} Tf 12 TL {x} {y} Td\n");
    lines.iter().for_each(|l| out.push_str(&format!("({l}) Tj T*\n")));
    out + "ET\n"
}

fn book(bytes: Vec<u8>) -> Book {
    Book::from_bytes(bytes).expect("the file opens")
}

fn one(content: &str) -> PageText {
    book(pages(&[content], "", "", &[], "")).text(0)
}

/// The range of some words in a page's text.
fn range(text: &PageText, words: &str) -> std::ops::Range<usize> {
    let start = text.text.find(words).unwrap_or_else(|| panic!("{words:?} is not in {:?}", text.text));
    start..start + words.len()
}

const ESSAY: [&str; 3] = ["What is said of the sub-", "stance is said of a self-", "conscious mind as well."];

#[test]
fn one_column_with_divided_words() {
    let text = one(&set(50.0, 500.0, 10.0, &ESSAY));
    assert_eq!(text.text, ESSAY.join("\n"));
    assert_eq!(text.quote(0..text.text.len()), "What is said of the substance is said of a self-conscious mind as well.");
    let boxes = text.boxes(range(&text, "sub-\nstance"));
    assert_eq!(boxes.len(), 2);
    // The first line stands 500 points from the bottom of a page of 600: its letters are just above 100 from the top.
    assert!(boxes[0][1] > 85.0 && boxes[0][1] < 95.0 && boxes[0][3] > 100.0 && boxes[0][3] < 105.0, "{boxes:?}");
    assert!(boxes[1][0] < 51.0 && boxes[1][1] > boxes[0][1] + 11.0, "{boxes:?}");
}

#[test]
fn a_point_gives_the_nearest_place() {
    let text = one(&set(50.0, 500.0, 10.0, &ESSAY));
    let mind = range(&text, "mind");
    let [x0, y0, x1, y1] = text.boxes(mind.clone())[0];
    let inside = text.at(x0.midpoint(x1), y0.midpoint(y1)).unwrap();
    assert!(mind.start < inside && inside < mind.end);
    assert_eq!(text.word_at(inside), mind);
    assert_eq!(text.at(x0 + 0.1, y0.midpoint(y1)), Some(mind.start));
    assert_eq!(text.at(0.0, 0.0), Some(0));
    assert_eq!(text.at(399.0, 99.0), Some(ESSAY[0].len()));
    assert_eq!(PageText::default().at(1.0, 1.0), None);
}

#[test]
fn every_character_has_a_box_in_order() {
    let text = one(&set(50.0, 500.0, 10.0, &ESSAY));
    let without_ends = text.text.chars().filter(|c| *c != '\n').count();
    assert_eq!(text.chars.len(), without_ends);
    assert!(text.chars.windows(2).all(|w| w[0].at < w[1].at));
    assert!(text.chars.iter().all(|c| text.text.is_char_boundary(c.at) && c.x1 >= c.x0 && c.y1 > c.y0));
}

const LEFT: [&str; 6] = [
    "The left column begins here",
    "and goes on for some lines",
    "with words of every length",
    "that are read to the end",
    "of the column before the",
    "eye goes up again to the",
];
const RIGHT: [&str; 6] = [
    "right one, which stands on",
    "the same lines as the left",
    "and must not be mixed up",
    "with it, as it would be if",
    "lines were read across the",
    "whole width of the page.",
];

#[test]
fn two_columns_are_read_one_after_the_other() {
    let wide = "A title that goes over the whole width of both of the columns below it";
    let note = "A note at the foot of the page that goes over the whole width of it too";
    let page = set(50.0, 540.0, 10.0, &[wide])
        + &set(50.0, 500.0, 10.0, &LEFT)
        + &set(210.0, 500.0, 10.0, &RIGHT)
        + &set(50.0, 60.0, 10.0, &[note]);
    let expected = [&[wide][..], &LEFT, &RIGHT, &[note]].concat().join("\n");
    assert_eq!(one(&page).text, expected);
    // The same, drawn line by line across both columns.
    let mut mixed = set(50.0, 540.0, 10.0, &[wide]);
    for i in 0..6 {
        let y = 500.0 - 12.0 * i as f32;
        mixed += &(set(50.0, y, 10.0, &[LEFT[i]]) + &set(210.0, y, 10.0, &[RIGHT[i]]));
    }
    mixed += &set(50.0, 60.0, 10.0, &[note]);
    assert_eq!(one(&mixed).text, expected);
}

#[test]
fn spaces_come_from_the_gaps() {
    let text = one("BT /F2 10 Tf 50 500 Td [(W) 80 (ords) -280 (without) -300 (spaces)] TJ ET");
    assert_eq!(text.text, "Words without spaces");
    let spaced = one("BT /F2 10 Tf 4 Tc 50 500 Td (CHAPTER) Tj 12 0 Td ET BT /F2 10 Tf 4 Tc 160 500 Td (ONE) Tj ET");
    assert_eq!(spaced.text, "CHAPTER ONE");
}

#[test]
fn speakers_and_numbers_stay_with_their_lines() {
    let mut talk = String::new();
    let says = ["What is it that we seek here?", "The same as before, I suppose.", "Then let us begin once more.", "By all means, let us begin."];
    for (i, words) in says.iter().enumerate() {
        let y = 500.0 - 14.0 * i as f32;
        talk += &(set(50.0, y, 10.0, &[["SOCRATES", "MENO"][i % 2]]) + &set(130.0, y, 10.0, &[words]));
    }
    let first = one(&talk).text;
    assert!(first.starts_with("SOCRATES What is it that we seek here?\nMENO The same"), "{first}");
    let mut list = String::new();
    for i in 0..9 {
        let y = 500.0 - 14.0 * i as f32;
        list += &(set(50.0, y, 10.0, &["A chapter of the book and its name"]) + &set(340.0, y, 10.0, &[&format!("{}", 11 * (i + 1))]));
    }
    assert!(one(&list).text.contains("its name 22\nA chapter"), "{}", one(&list).text);
}

#[test]
fn numbers_in_the_margin_do_not_come_between_the_lines() {
    let line = "A line of the text that is long enough to count as one";
    let page = set(60.0, 500.0, 10.0, &[line; 12]) + &set(330.0, 452.0, 8.0, &["1094a5"]);
    let text = one(&page).text;
    assert_eq!(text, [&[line; 12][..], &["1094a5"]].concat().join("\n"));
}

#[test]
fn raised_numbers_and_initials_belong_to_their_line() {
    let page = "BT /F2 30 Tf 50 476 Td (T) Tj ET ".to_owned()
        + &set(70.0, 488.0, 10.0, &["he first line of a chapter", "and the second beside it"])
        + "BT /F2 10 Tf 50 452 Td (has a note) Tj /F2 6 Tf 4 Ts (12) Tj 0 Ts /F2 10 Tf ( here.) Tj ET";
    assert_eq!(one(&page).text, "The first line of a chapter\nand the second beside it\nhas a note12 here.");
}

#[test]
fn bold_made_by_drawing_twice_is_read_once() {
    let page = set(50.0, 500.0, 10.0, &["Being and time"]) + &set(50.3, 500.0, 10.0, &["Being and time"]);
    assert_eq!(one(&page).text, "Being and time");
}

#[test]
fn accents_set_apart_are_put_on_their_letters() {
    let page = "BT /F2 10 Tf 50 500 Td [(Poincar) ] TJ [(\\264) 388 (e) ] TJ ( wrote) Tj ET";
    assert_eq!(one(page).text, "Poincaré wrote");
}

#[test]
fn printed_numbers_contents_title_and_author() {
    let labels = "/PageLabels << /Nums [0 << /S /r /St 11 >> 2 << /S /D /St 214 >> 3 << /S /D /P (A-) >>] >> /Outlines 13 0 R";
    let more = [
        "<< /First 14 0 R /Last 14 0 R >>",
        "<< /Title (Part One) /First 15 0 R /Last 16 0 R >>",
        "<< /Title <FEFF00DC0062006500720020> /Dest [7 0 R /Fit] /Next 16 0 R >>",
        "<< /Title (Second) /A << /S /GoTo /D [9 0 R /XYZ 0 0 0] >> /Next 15 0 R >>",
        "<< /Title (On  Liberty) /Author (J. S. Mill) >>",
    ];
    let line = set(50.0, 500.0, 10.0, &["Words"]);
    let b = book(pages(&[line.as_str(); 4], "", labels, &more, "/Info 17 0 R"));
    assert_eq!((0..5).map(|p| b.label(p)).collect::<Vec<_>>(), ["xi", "xii", "214", "A-1", "5"]);
    let contents = [(0, "Part One".to_owned(), 1), (1, "Über".to_owned(), 1), (1, "Second".to_owned(), 2)];
    assert_eq!(b.contents(), contents);
    assert_eq!((b.title().as_deref(), b.author().as_deref()), (Some("On Liberty"), Some("J. S. Mill")));
    let plain = book(pages(&[&line], "", "", &["<< /Title (Microsoft Word - x.doc) >>"], "/Info 7 0 R"));
    assert_eq!((plain.pages(), plain.label(0), plain.title(), plain.author()), (1, "1".to_owned(), None, None));
}

#[test]
fn a_page_is_drawn_on_white() {
    let b = book(pages(&[&set(50.0, 500.0, 20.0, &ESSAY)], "", "", &[], ""));
    let begun = Instant::now();
    let drawn = b.draw(0, 1.5);
    println!("drawn in {:?}", begun.elapsed());
    assert_eq!((drawn.width, drawn.height), (600, 900));
    assert_eq!(drawn.bgra.len(), 600 * 900 * 4);
    assert_eq!(drawn.bgra[..4], [255; 4]);
    assert!(drawn.bgra.chunks(4).any(|p| p[0] < 64 && p[3] == 255), "nothing is drawn");
    // The ink is where the text says it is.
    let [x0, y0, x1, y1] = b.text(0).boxes(0..4)[0].map(|v| (v * 1.5) as usize);
    let ink = |x: usize, y: usize| drawn.bgra[(y * 600 + x) * 4] < 128;
    assert!((y0..y1).any(|y| (x0..x1).any(|x| ink(x, y))));
    assert!(!(0..y0 - 2).any(|y| (0..600).any(|x| ink(x, y))));
    // Blue, green, red: a red page is red.
    let red = book(pages(&["1 0 0 rg 0 0 400 600 re f"], "", "", &[], "")).draw(0, 0.1);
    assert_eq!((red.width, red.height, &red.bgra[..4]), (40, 60, &[0, 0, 255, 255][..]));
}

#[test]
fn a_huge_picture_is_drawn_smaller() {
    let b = book(pages(&[""], "", "", &[], ""));
    let drawn = b.draw(0, 1000.0);
    assert!(u64::from(drawn.width) * u64::from(drawn.height) <= 40_100_000 && drawn.width > 5000);
    assert_eq!(drawn.bgra.len(), drawn.width as usize * drawn.height as usize * 4);
    assert_eq!(b.draw(0, f32::NAN).width, 400);
    assert_eq!(b.draw(7, 1.0).bgra[0], 255);
}

#[test]
fn a_turned_page_is_seen_upright() {
    // The page is turned by 90 degrees, and its type runs up the sheet so that it is level when the page is seen.
    let content = "BT /F2 10 Tf 0 1 -1 0 100 50 Tm 12 TL (The first line) Tj T* (and the next) Tj ET";
    let b = book(pages(&[content], "/Rotate 90", "", &[], ""));
    assert_eq!(b.size(0), (600.0, 400.0));
    let drawn = b.draw(0, 1.0);
    assert_eq!((drawn.width, drawn.height), (600, 400));
    let text = b.text(0);
    assert_eq!(text.text, "The first line\nand the next");
    let [x0, y0, x1, y1] = text.boxes(0..3)[0];
    assert!(x0 > 49.0 && x1 < 80.0 && y0 > 85.0 && y1 < 105.0, "{:?}", [x0, y0, x1, y1]);
    let ink = |x: usize, y: usize| drawn.bgra[(y * 600 + x) * 4] < 160;
    assert!((y0 as usize..y1 as usize).any(|y| (x0 as usize..x1 as usize).any(|x| ink(x, y))));
}

#[test]
fn type_up_the_margin_comes_last() {
    let page = "BT /F2 10 Tf 0 1 -1 0 20 100 Tm (Downloaded from a library) Tj ET ".to_owned() + &set(50.0, 500.0, 10.0, &ESSAY);
    let text = one(&page);
    assert_eq!(text.text, format!("{}\nDownloaded from a library", ESSAY.join("\n")));
    let up = text.boxes(range(&text, "Downloaded"))[0];
    assert!(up[2] - up[0] < 12.0 && up[3] - up[1] > 30.0 && up[0] > 8.0 && up[2] < 25.0, "{up:?}");
}

#[test]
fn words_are_found_on_every_page() {
    let (a, b) = (set(50.0, 500.0, 10.0, &ESSAY), set(50.0, 500.0, 10.0, &["No such word"]));
    let book = book(pages(&[&a, &b, &a], "", "", &[], ""));
    let mut told = Vec::new();
    find(&book, " SUBSTANCE is", &mut |page, ranges| {
        told.push((page, ranges.iter().map(|r| book.text(page).text[r.clone()].to_owned()).collect::<Vec<_>>()));
        true
    });
    let hit = vec!["sub-\nstance is".to_owned()];
    assert_eq!(told, [(0, hit.clone()), (1, vec![]), (2, hit)]);
    let mut pages = 0;
    find(&book, "mind", &mut |_, _| { pages += 1; false });
    assert_eq!(pages, 1);
    find(&book, "  ", &mut |_, _| panic!("nothing was asked"));
}

#[test]
fn bad_files_end_in_an_error() {
    let damaged = |bytes: Vec<u8>| matches!(Book::from_bytes(bytes), Err(PdfError::Damaged(_)));
    assert!(damaged(Vec::new()));
    assert!(damaged(b"This is not a PDF at all.".to_vec()));
    assert!(damaged((0..5000_u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect()));
    assert!(matches!(Book::open(std::path::Path::new("no/such/book.pdf")), Err(PdfError::NotFound)));
    // Cut off or scrambled anywhere, a file gives an error or some pages, and never a panic.
    let whole = pages(&[&set(50.0, 500.0, 10.0, &ESSAY)], "", "/PageLabels << /Nums [0 << /S /r >>] >>", &[], "");
    for i in 0..40 {
        let mut cut = whole[..whole.len() * i / 40].to_vec();
        let mut broken = whole.clone();
        let at = whole.len() * i / 40;
        broken[at..(at + 9).min(whole.len())].fill(b'9');
        cut.push(b'\n');
        for bytes in [cut, broken] {
            if let Ok(b) = Book::from_bytes(bytes) {
                let _ = (b.text(0), b.draw(0, 0.2), b.label(0), b.contents());
            }
        }
    }
}

#[test]
fn a_page_that_draws_itself_ends() {
    // A form that shows itself, twice each time.
    let content = "/X Do /X Do";
    let form = format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 400 600] /Resources << /XObject << /X 7 0 R >> >> /Length {} >>\nstream\n\
         {content}\nendstream",
        content.len()
    );
    let bytes = pages(&["/X Do"], "/Group << >>", "", &[&form], "");
    let bytes = String::from_utf8(bytes).unwrap().replace("/Font << /F1 3 0 R /F2 ", "/XObject << /X 7 0 R >> /Font << /F2 ");
    // The places in the file have moved; the reader finds its objects again.
    let begun = Instant::now();
    if let Ok(b) = Book::from_bytes(bytes.into_bytes()) {
        let _ = (b.text(0), b.draw(0, 0.2));
    }
    assert!(begun.elapsed().as_secs() < 100);
}
