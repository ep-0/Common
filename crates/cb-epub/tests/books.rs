//! Books made in `made.rs`, read as a reader of the app reads them, and what can go wrong with one.

use cb_epub::{EpubError, Kind, from_bytes, made};

fn texts(book: &cb_epub::Book, chapter: usize) -> Vec<String> {
    book.chapters[chapter].blocks.iter().map(cb_epub::Block::text).collect()
}

#[test]
fn a_book_has_its_title_author_chapters_and_contents() {
    let book = from_bytes(&made::republic()).expect("the book is read");
    assert_eq!(book.title.as_deref(), Some("The Republic"));
    assert_eq!(book.author.as_deref(), Some("Plato"), "the translator is not the author");
    // The cover is only a picture.
    assert_eq!(book.chapters.len(), 2);
    assert_eq!(texts(&book, 0)[..2], ["Book I".to_owned(), made::PIRAEUS.to_owned()]);
    let seventh = texts(&book, 1);
    assert_eq!(seventh[1], made::CAVE);
    let quote = book.chapters[1].blocks.iter().find(|b| b.kind == Kind::Quote).expect("a block quotation");
    assert_eq!(quote.text(), "Better to be the poor servant of a poor master,");
    let like = &book.chapters[1].blocks[5];
    assert!(like.spans.iter().any(|s| s.italic && s.text == "ourselves"), "{like:?}");
    let contents: Vec<(&str, usize, usize)> = book.contents.iter().map(|e| (e.name.as_str(), e.chapter, e.block)).collect();
    assert_eq!(contents, [("Book I", 0, 0), ("Book VII", 1, 0)]);
    assert_eq!(book.chapters[1].name.as_deref(), Some("Book VII"));
    assert_eq!(book.place_name(1, 3), "bk. VII");
    assert_eq!(book.place_name(0, 1), "bk. I");
}

#[test]
fn an_older_book_has_its_contents_in_toc_ncx() {
    let book = from_bytes(&made::ethics()).expect("the book is read");
    assert_eq!(book.title.as_deref(), Some("Nicomachean Ethics"));
    assert_eq!(book.author.as_deref(), Some("Aristotle"));
    assert_eq!(book.chapters.len(), 2);
    assert_eq!(texts(&book, 0)[0], "NICOMACHEAN\u{a0}ETHICS");
    let first = texts(&book, 1);
    assert_eq!(first[2], made::EVERY_ART);
    assert!(first[3].contains("ends\u{2014}some are activities"), "{}", first[3]);
    assert!(!first.iter().any(|t| t.contains("never run")), "nothing of the script is in the words");
    let contents: Vec<(u8, &str, usize, usize)> =
        book.contents.iter().map(|e| (e.depth, e.name.as_str(), e.chapter, e.block)).collect();
    assert_eq!(contents, [(0, "Title Page", 0, 0), (0, "BOOK I", 1, 0), (1, "Chapter 1", 1, 1), (1, "Chapter 2", 1, 4)]);
    // In the second chapter of the first book.
    let at = first.iter().position(|t| t == made::SOME_END).expect("the words");
    assert_eq!(book.place_name(1, at), "bk. I, ch. 2");
    assert_eq!(book.place_name(1, 0), "bk. I");
    assert_eq!(book.place_name(0, 1), "Title Page");
}

#[test]
fn a_book_that_is_not_there_or_not_a_book_is_said_to_be_so() {
    let gone = std::env::temp_dir().join("cb-epub-no-such-book.epub");
    assert_eq!(cb_epub::open(&gone), Err(EpubError::NotFound));
    assert!(matches!(from_bytes(b"PK\x03\x04 and nothing more"), Err(EpubError::Damaged(_))));
    assert!(matches!(from_bytes(b""), Err(EpubError::Damaged(_))));
    assert!(matches!(from_bytes(&made::broken()), Err(EpubError::Damaged(_))));
    assert_eq!(from_bytes(&made::locked()), Err(EpubError::Locked));
    // Cut off in the middle.
    let whole = made::republic();
    for cut in [10, whole.len() / 3, whole.len() / 2, whole.len() - 30] {
        assert!(from_bytes(&whole[..cut]).is_err(), "cut at {cut}");
    }
}

#[test]
fn a_hostile_book_ends_in_an_error_or_in_less_text() {
    // Many megabytes from a few kilobytes: not unpacked.
    let bomb = made::bomb();
    assert!(bomb.len() < 200_000, "{}", bomb.len());
    match from_bytes(&bomb) {
        Err(EpubError::Damaged(why)) => assert!(why.contains("too large"), "{why}"),
        other => panic!("{other:?}"),
    }
    // Nested deeper than any book: what is that deep is left out.
    let book = from_bytes(&made::nested()).expect("the rest is read");
    assert_eq!(texts(&book, 0), ["On the surface."]);
}

#[test]
fn a_book_is_read_from_its_file() {
    let path = std::env::temp_dir().join(format!("cb-epub-{}.epub", std::process::id()));
    std::fs::write(&path, made::republic()).expect("the file");
    let book = cb_epub::open(&path).expect("the book is read");
    std::fs::remove_file(&path).ok();
    assert_eq!(book.chapters.len(), 2);
}

#[test]
fn a_book_of_several_works_names_the_work_with_its_book() {
    let book = from_bytes(&made::dialogues()).expect("the book is read");
    let contents: Vec<(u8, &str)> = book.contents.iter().map(|e| (e.depth, e.name.as_str())).collect();
    assert_eq!(
        contents,
        [(0, "Euthyphro"), (0, "The Republic"), (1, "Book I"), (1, "Book VII"), (0, "THE LAWS"), (1, "Book VII")]
    );
    // "bk. VII" alone could be of the Republic or of the Laws.
    assert_eq!(book.place_name(2, 1), "Republic, bk. VII");
    assert_eq!(book.place_name(3, 1), "Laws, bk. VII");
    assert_eq!(book.place_name(1, 2), "Republic, bk. I");
    assert_eq!(book.place_name(0, 1), "Euthyphro");
    // A book of one work is as it was.
    let republic = from_bytes(&made::republic()).expect("the book is read");
    assert_eq!(republic.place_name(1, 3), "bk. VII");
}

#[test]
fn a_book_that_declares_growing_names_is_read_without_them() {
    let bytes = made::laughter();
    assert!(bytes.len() < 64_000, "{}", bytes.len());
    let started = std::time::Instant::now();
    // The container, the package, the contents and the chapter each declare them.
    let book = from_bytes(&bytes).expect("the book is read");
    assert_eq!(book.title.as_deref(), Some("Laughter"));
    assert_eq!(texts(&book, 0), ["Before.", "After."]);
    let contents: Vec<&str> = book.contents.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(contents, ["Chapter One"]);
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
}

#[test]
fn a_spine_that_names_a_chapter_again_and_again_has_it_once() {
    let book = from_bytes(&made::long_spine(1, 10_000, 0, 0)).expect("the book is read");
    assert_eq!(book.chapters.len(), 1);
    assert_eq!(texts(&book, 0), ["Chapter 0."]);
    // More chapters than any book has: the rest are left out.
    let many = cb_epub::MOST_CHAPTERS + 10;
    let book = from_bytes(&made::long_spine(many, 1, 0, 0)).expect("the book is read");
    assert_eq!(book.chapters.len(), cb_epub::MOST_CHAPTERS);
    assert_eq!(texts(&book, cb_epub::MOST_CHAPTERS - 1), [format!("Chapter {}.", cb_epub::MOST_CHAPTERS - 1)]);
}

#[test]
fn a_spine_of_many_chapters_that_are_not_there_is_read_quickly() {
    // Before the fix each of these looked through all twenty thousand files of the zip: some minutes.
    let bytes = made::long_spine(1, 1, 60_000, 19_990);
    let started = std::time::Instant::now();
    let book = from_bytes(&bytes).expect("the book is read");
    assert_eq!(book.chapters.len(), 1);
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "{:?}", started.elapsed());
}

#[test]
fn contents_nested_deep_are_read_quickly() {
    // Before the fix each line counted all the lines around it: as the square of their number.
    const DEEP: usize = 100_000;
    for ncx in [false, true] {
        let bytes = made::deep_contents(DEEP, ncx);
        let started = std::time::Instant::now();
        let book = from_bytes(&bytes).expect("the book is read");
        assert_eq!(book.contents.len(), DEEP, "ncx {ncx}");
        let depths: Vec<u8> = book.contents.iter().take(10).map(|e| e.depth).collect();
        assert_eq!(depths, [0, 1, 2, 3, 4, 5, 6, 7, 8, 8], "ncx {ncx}");
        assert_eq!(book.contents[DEEP - 1].name, format!("Line {}", DEEP - 1));
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "ncx {ncx}: {:?}", started.elapsed());
    }
}
