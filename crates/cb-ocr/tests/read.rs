//! Windows reads the words of a page of the made book, drawn as a scanner would have seen it.

#[cfg(windows)]
#[test]
fn the_words_of_a_drawn_page_are_read() {
    let book = cb_pdf::Book::from_bytes(cb_pdf::made::metaphysics()).expect("it opens");
    // 300 dots to the inch.
    let started = std::time::Instant::now();
    let drawn = book.draw(0, 300. / 72.);
    let (drawing, started) = (started.elapsed(), std::time::Instant::now());
    let lines = cb_ocr::read(&drawn.bgra, drawn.width, drawn.height).expect("this PC reads English");
    eprintln!("a page of {} by {} pixels was drawn in {drawing:?} and read in {:?}", drawn.width, drawn.height, started.elapsed());

    // Most of the first line's words, whatever the capitals and the stop.
    let plain = |w: &str| w.to_lowercase().trim_end_matches('.').to_owned();
    let first: Vec<String> = lines.first().map(|l| l.words.iter().map(|w| plain(&w.text)).collect()).unwrap_or_default();
    let wanted = ["all", "men", "by", "nature", "desire", "to", "know"];
    let found = wanted.iter().filter(|w| first.iter().any(|f| f == *w)).count();
    assert!(found >= 6, "{first:?}");
    assert!((3..=5).contains(&lines.len()), "{lines:?}");

    // The words stand where they were drawn: the first letter 50 points in, the line about 64 to 70 points down.
    let all = &lines[0].words[0];
    let k = 300. / 72.;
    assert!((45. * k..56. * k).contains(&all.x0), "{all:?}");
    assert!((58. * k..68. * k).contains(&all.y0) && (66. * k..76. * k).contains(&all.y1), "{all:?}");
}

#[cfg(windows)]
#[test]
fn a_page_of_the_scanned_book_is_read() {
    let book = cb_pdf::Book::from_bytes(cb_pdf::made::scanned()).expect("it opens");
    let started = std::time::Instant::now();
    let drawn = book.draw(1, 300. / 72.);
    let lines = cb_ocr::read(&drawn.bgra, drawn.width, drawn.height).expect("this PC reads English");
    eprintln!("a page of the scanned book was drawn and read in {:?}", started.elapsed());
    let words: Vec<&str> = lines.iter().flat_map(|l| &l.words).map(|w| w.text.as_str()).collect();
    assert!(words.iter().any(|w| w.eq_ignore_ascii_case("wisdom")), "{words:?}");
}

#[test]
fn a_picture_that_is_not_whole_is_not_read() {
    assert!(matches!(cb_ocr::read(&[255; 12], 2, 2), Err(cb_ocr::Unread::Failed(_))));
    assert!(matches!(cb_ocr::read(&[], 0, 0), Err(cb_ocr::Unread::Failed(_))));
}
