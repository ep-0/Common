//! Books read beside an essay: one row for a file, where it was left, and the passages marked in it.

use std::path::PathBuf;

use cb_types::{BookMark, BookMarkId, Timestamp};

use super::store;

#[tokio::test]
async fn a_book_is_known_by_its_file_and_opens_where_it_was_left() {
    let (s, _dir) = store();
    let book = s.books().open(PathBuf::from("C:\\Books\\Metaphysics.pdf")).await.expect("open");
    assert_eq!((book.page, book.title.clone(), book.name()), (0, None, "Metaphysics".to_owned()));
    s.books().name(book.id, Some("Metaphysics ".into()), Some("Aristotle".into())).await.expect("name");
    s.books().leave(book.id, 12, 0.25, 1.5).await.expect("leave");

    let other = s.books().open(PathBuf::from("C:\\Books\\Ethics.pdf")).await.expect("open");
    let again = s.books().open(PathBuf::from("c:/books/metaphysics.PDF")).await.expect("open");
    assert_eq!((again.id, again.page, again.place, again.zoom), (book.id, 12, 0.25, 1.5));
    assert_eq!((again.title.as_deref(), again.author.as_deref()), (Some("Metaphysics"), Some("Aristotle")));
    let ids: Vec<_> = s.books().all().await.expect("all").into_iter().map(|b| b.id).collect();
    assert_eq!(ids, [book.id, other.id], "the one opened last first");

    let moved = s.books().found(book.id, PathBuf::from("D:\\Metaphysics.pdf")).await.expect("found");
    assert_eq!((moved.id, moved.page), (book.id, 12));
    let taken = s.books().found(other.id, PathBuf::from("D:\\Metaphysics.pdf")).await.expect("found");
    assert_eq!(taken.id, book.id, "a file is one book");
}

#[tokio::test]
async fn marks_stay_in_the_book_and_come_back() {
    let (s, _dir) = store();
    let book = s.books().open(PathBuf::from("C:\\Books\\Metaphysics.pdf")).await.expect("open").id;
    let mark = |page, start, words: &str| BookMark {
        id: BookMarkId::new(),
        book,
        page,
        start,
        end: start + words.len() as u32,
        words: words.into(),
        label: (214 + page).to_string(),
        created_at: Timestamp::now(),
    };
    let (second, first) = (mark(3, 0, "wonder"), mark(1, 7, "by nature"));
    for m in [&second, &first] {
        s.books().keep_mark(m.clone()).await.expect("keep");
    }
    assert_eq!(s.books().marks(book).await.expect("marks"), [first.clone(), second.clone()]);
    s.books().delete_mark(first.id, true).await.expect("delete");
    assert_eq!(s.books().marks(book).await.expect("marks"), [second.clone()]);
    s.books().delete_mark(first.id, false).await.expect("undo");
    assert_eq!(s.books().marks(book).await.expect("marks"), [first, second]);
}
