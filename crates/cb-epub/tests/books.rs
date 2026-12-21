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
        // No more lines than any book has.
        let most = cb_epub::MOST_LINES;
        assert_eq!(book.contents.len(), most, "ncx {ncx}");
        let depths: Vec<u8> = book.contents.iter().take(10).map(|e| e.depth).collect();
        assert_eq!(depths, [0, 1, 2, 3, 4, 5, 6, 7, 8, 8], "ncx {ncx}");
        assert_eq!(book.contents[most - 1].name, format!("Line {}", most - 1));
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "ncx {ncx}: {:?}", started.elapsed());
    }
}

#[test]
fn lines_inside_the_links_of_others_are_lines_of_their_own() {
    // Before the fix each line took the words of up to a thousand nodes inside it, and all the lines were kept: a
    // book of a few kilobytes made hundreds of thousands of lines and a hundred megabytes of names.
    const COUNT: usize = 30_000;
    for ncx in [false, true] {
        let bytes = made::lines_in_links(COUNT, ncx);
        assert!(bytes.len() < 200_000, "{}", bytes.len());
        let started = std::time::Instant::now();
        let book = from_bytes(&bytes).expect("the book is read");
        assert_eq!(book.contents.len(), cb_epub::MOST_LINES, "ncx {ncx}");
        for (ix, e) in book.contents.iter().enumerate() {
            assert_eq!(e.name, format!("Line {ix}"), "ncx {ncx}");
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(30), "ncx {ncx}: {:?}", started.elapsed());
    }
}

#[test]
fn every_place_under_a_work_names_the_work() {
    let book = from_bytes(&made::collected()).expect("the book is read");
    // The title page, the imprint, the preface, "Complete Works", the Republic, the Laws, the appendix, the colophon.
    assert_eq!(book.chapters.len(), 8);
    let at = |chapter: usize, words: &str| {
        let block = book.chapters[chapter].blocks.iter().position(|b| b.text().starts_with(words)).expect(words);
        book.place_name(chapter, block)
    };
    // The works are under a line that holds them all, and Jowett's introductions are told apart by their works.
    assert_eq!(at(4, made::LONGEST_OF_HIS_WORKS), "Republic, Introduction and Analysis");
    assert_eq!(at(5, "Words of the analysis"), "Laws, Introduction and Analysis");
    assert_eq!(at(4, "And now, I said"), "Republic, bk. VII");
    assert_eq!(at(5, "Of the nurture"), "Laws, bk. VII");
    // A line too long to cite gives way to the line around it.
    assert_eq!(at(5, "Words of the excursus"), "Laws, Introduction and Analysis");
    // Works in an appendix.
    assert_eq!(at(6, "Words of the introduction"), "Lesser Hippias, Introduction");
    assert_eq!(at(6, "Words of the dialogue"), "Lesser Hippias");
    assert_eq!(at(6, "Words of another"), "Menexenus");
    // Front matter is not a work; a name too long is made shorter, never the number of its file ("ch. 3").
    assert_eq!(at(2, "Words of the preface"), "Preface to the Second and Third\u{2026}");
    assert_eq!(at(1, "Made for trials"), "Imprint");
    assert_eq!(at(3, "Complete Works"), "Complete Works");
}

#[test]
fn a_book_of_one_work_does_not_name_it() {
    let book = from_bytes(&made::novel()).expect("the book is read");
    assert_eq!(book.title.as_deref(), Some("Pride & Prejudice"));
    // Not "Pride and Prejudice, ch. 1": the line is the book itself, written otherwise.
    assert_eq!(book.place_name(2, 1), "ch. 2");
    assert_eq!(book.place_name(1, 1), "ch. 1");
    let contents: Vec<(u8, &str)> = book.contents.iter().map(|e| (e.depth, e.name.as_str())).collect();
    assert_eq!(contents, [(0, "Title Page"), (0, "Pride and Prejudice"), (1, "Chapter 1"), (1, "Chapter 2")]);
}

#[test]
fn letters_that_are_not_seen_are_not_in_the_words() {
    let book = from_bytes(&made::novel()).expect("the book is read");
    assert_eq!(texts(&book, 1), ["Chapter 1".to_owned(), made::TRUTH.to_owned()]);
}

#[test]
fn a_chapter_title_under_its_number_is_cited_by_the_number() {
    let book = from_bytes(&made::wonderland()).expect("the book is read");
    assert!(book.contents.is_empty());
    assert_eq!(texts(&book, 0)[..2], ["CHAPTER III.".to_owned(), "A Caucus-Race and a Long Tale".to_owned()]);
    assert_eq!(book.place_name(0, 2), "ch. III");
}
