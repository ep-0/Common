//! FakeCore's footnotes for books read beside an essay: the same as the real core's in its default style, and one work
//! for one book, even when it is named after it was first cited.

mod common;

use std::path::PathBuf;

use cb_types::DocId;
use common::{get, start_empty};

/// The label of the footnote at the front of a citation, `[^key]`.
fn key_of(cited: &str) -> String {
    cited.trim_start_matches("[^").split(']').next().unwrap_or_default().to_owned()
}

#[test]
fn a_book_is_cited_as_the_real_core_cites_it() {
    let api = start_empty();
    let book = get(api.open_book(PathBuf::from("C:/books/metaphysics.pdf")));
    get(api.name_book(book.id, Some("Metaphysics".into()), Some("Aristotle".into())));

    let full = get(api.cite_book(book.id, "p. 214".into(), vec![]));
    assert_eq!(full, "[^aristotle-metaphysics_b]\n\n[^aristotle-metaphysics_b]: Aristotle, *Metaphysics*, 214.");
    let before = vec!["aristotle-metaphysics_b".to_owned()];
    let short = get(api.cite_book(book.id, "1028a10-15".into(), before));
    assert!(short.ends_with(": Aristotle, *Metaphysics* 1028a10\u{2013}15."), "{short}");
    for (place, note) in [
        ("514a", "Aristotle, *Metaphysics* 514a."),
        ("pp. 12-14", "Aristotle, *Metaphysics*, 12\u{2013}14."),
        ("bk. VII", "Aristotle, *Metaphysics*, bk. VII."),
        ("bk. I, ch. 2", "Aristotle, *Metaphysics*, bk. I, ch. 2."),
    ] {
        let cited = get(api.cite_book(book.id, place.into(), vec![]));
        assert!(cited.ends_with(&format!("]: {note}")), "{place}: {cited}");
    }

    // A short note names the author by the family name and the work up to its subtitle.
    let later = get(api.open_book(PathBuf::from("C:/books/existentialism.pdf")));
    get(api.name_book(later.id, Some("Existentialism: A Short Guide".into()), Some("Mary Warnock".into())));
    let first = get(api.cite_book(later.id, "45".into(), vec![]));
    assert!(first.ends_with("]: Mary Warnock, *Existentialism: A Short Guide*, 45."), "{first}");
    let again = get(api.cite_book(later.id, "46".into(), vec![key_of(&first)]));
    assert!(again.ends_with("]: Warnock, *Existentialism*, 46."), "{again}");
}

#[test]
fn a_book_named_after_it_was_cited_stays_one_work() {
    let api = start_empty();
    let book = get(api.open_book(PathBuf::from("C:/books/scan_12.pdf")));
    let first = get(api.cite_book(book.id, "p. 3".into(), vec![]));
    assert!(first.ends_with("]: *scan\\_12*, 3."), "unnamed, it is cited by the name of its file: {first}");
    let key = key_of(&first);

    get(api.name_book(book.id, Some("Metaphysics".into()), Some("Aristotle".into())));
    let doc = DocId::new();
    let named = get(api.bibliography(doc, format!("One{first}\n")));
    let works: Vec<&str> = named.works.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(works, ["Aristotle. *Metaphysics*."], "the bibliography has the name it has now");

    let second = get(api.cite_book(book.id, "p. 4".into(), vec![]));
    assert!(second.starts_with(&format!("[^{key}]")), "the same key: {second}");
    assert!(second.ends_with("]: Aristotle, *Metaphysics*, 4."), "{second}");
    let both = get(api.bibliography(doc, format!("One{first}\n\nTwo{second}\n")));
    assert_eq!(both.works.len(), 1, "{:?}", both.works);
    assert_eq!(get(api.cited_book(key)), Some(book.id));
}
