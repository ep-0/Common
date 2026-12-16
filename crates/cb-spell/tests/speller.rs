//! Speller behaviour against the fixture dictionary and the bundled en_US dictionary (DESIGN §12 `cb-spell`: `load_paths`
//! on a fixture dictionary; `load_bundled` finds "commonplace" and flags "teh"; `learn` persists to the user
//! dictionary), plus the paragraph cache, the skip rules end to end and concurrent use.

#![allow(
    clippy::single_range_in_vec_init,
    reason = "expected values are lists of misspelled byte ranges, some with one element"
)]

mod common;

use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier, OnceLock};
use std::thread;

use cb_spell::{BUNDLED_LANGUAGE, MAX_SUGGESTIONS, SpellError, Speller};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

/// A user dictionary path in a fresh temporary directory (the directory guard must outlive the speller).
fn user_dict() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("create a temporary directory");
    let path = dir.path().join("dict").join("user.dic");
    (dir, path)
}

fn bundled() -> (tempfile::TempDir, Speller) {
    let (dir, path) = user_dict();
    let speller = Speller::load_bundled(path).expect("load the bundled dictionary");
    (dir, speller)
}

/// The text of every misspelled range.
fn flagged<'a>(speller: &Speller, paragraph: &'a str) -> Vec<&'a str> {
    speller
        .check_paragraph(paragraph)
        .iter()
        .map(|r| &paragraph[r.clone()])
        .collect()
}

fn load_err(result: Result<Speller, SpellError>) -> SpellError {
    match result {
        Ok(_) => panic!("expected the load to fail"),
        Err(e) => e,
    }
}

// ----------------------------------------------------------------------------------------------------------------
// Loading
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn load_paths_reads_a_fixture_dictionary() {
    let (_dir, user) = user_dict();
    let speller =
        Speller::load_paths(&fixture("tiny.aff"), &fixture("tiny.dic"), user.clone()).unwrap();
    // Suffix rules, casing rules and the ICONV apostrophe rule all apply.
    assert_eq!(
        flagged(
            &speller,
            "Commonplace books, the HAPAX: Seneca keeps don’t wrod."
        ),
        ["wrod"]
    );
    assert!(
        flagged(&speller, "seneca").len() == 1,
        "a capitalized stem is not accepted in lower case"
    );
    // Loading never creates the user dictionary.
    assert!(!user.exists());
}

#[test]
fn load_takes_dictionary_text() {
    let aff = fs::read_to_string(fixture("tiny.aff")).unwrap();
    let dic = fs::read_to_string(fixture("tiny.dic")).unwrap();
    let (_dir, user) = user_dict();
    // A BOM in the strings is ignored.
    let speller = Speller::load(&format!("\u{FEFF}{aff}"), &dic, user).unwrap();
    assert_eq!(flagged(&speller, "the commonplace book wrod"), ["wrod"]);
}

#[test]
fn load_paths_decodes_latin1_dictionaries() {
    let dir = tempfile::tempdir().unwrap();
    let aff = dir.path().join("fr.aff");
    let dic = dir.path().join("fr.dic");
    fs::write(&aff, b"SET ISO8859-1\nTRY esianrtolcdugmph\n").unwrap();
    fs::write(&dic, b"2\ncaf\xE9\nna\xEFve\n").unwrap();
    let speller = Speller::load_paths(&aff, &dic, dir.path().join("user.dic")).unwrap();
    assert!(flagged(&speller, "café naïve").is_empty());
    assert_eq!(flagged(&speller, "café cafe"), ["cafe"]);
}

#[test]
fn load_paths_reports_missing_files_as_io_errors() {
    let (_dir, user) = user_dict();
    let missing = fixture("missing.aff");
    match load_err(Speller::load_paths(&missing, &fixture("tiny.dic"), user)) {
        SpellError::Io(msg) => assert!(msg.contains("missing.aff"), "{msg}"),
        other => panic!("expected SpellError::Io, got {other:?}"),
    }
}

#[test]
fn malformed_dictionaries_are_dictionary_errors() {
    let (_dir, user) = user_dict();
    // Numeric flags, but a flag that is not a number.
    let err = load_err(Speller::load("FLAG num\n", "1\nword/abc\n", user.clone()));
    assert!(matches!(err, SpellError::Dictionary(_)), "{err:?}");
    // A declared encoding that is not supported, with non-ASCII text.
    let dir = tempfile::tempdir().unwrap();
    let aff = dir.path().join("ru.aff");
    let dic = dir.path().join("ru.dic");
    fs::write(&aff, b"SET KOI8-R\n").unwrap();
    fs::write(&dic, b"1\n\xC1\xC2\n").unwrap();
    let err = load_err(Speller::load_paths(&aff, &dic, user));
    assert!(
        matches!(err, SpellError::Dictionary(ref m) if m.contains("KOI8-R")),
        "{err:?}"
    );
}

#[test]
fn an_unreadable_user_dictionary_leaves_spell_checking_on() {
    let dir = tempfile::tempdir().unwrap();
    // The user dictionary path is a directory: it exists but cannot be read.
    let speller = Speller::load_bundled(dir.path().to_path_buf())
        .expect("the main dictionary works without the user's words");
    assert_eq!(flagged(&speller, "teh commonplace book"), ["teh"]);
    // learn reads the file again first, and reports why it cannot.
    let err = speller.learn("Zettelkasten").unwrap_err();
    assert!(err.to_string().contains("user dictionary"), "{err}");
    assert_eq!(flagged(&speller, "Zettelkasten"), ["Zettelkasten"]);
}

#[test]
fn a_user_dictionary_unreadable_at_load_is_read_by_learn() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user.dic");
    fs::create_dir(&user).unwrap();
    let speller = Speller::load_bundled(user.clone()).unwrap();
    // The file becomes readable later in the session.
    fs::remove_dir(&user).unwrap();
    fs::write(&user, "hapax\n").unwrap();
    assert_eq!(flagged(&speller, "a hapax"), ["hapax"]);

    speller.learn("Zettelkasten").unwrap();
    assert_eq!(fs::read_to_string(&user).unwrap(), "hapax\nZettelkasten\n");
    // Both the saved word and the learned one are accepted, cached paragraphs included.
    assert!(flagged(&speller, "a hapax").is_empty());
    assert!(flagged(&speller, "my Zettelkasten").is_empty());
    // Learning a word that was saved before does not append it again.
    speller.learn("hapax").unwrap();
    assert_eq!(fs::read_to_string(&user).unwrap(), "hapax\nZettelkasten\n");
}

#[test]
fn user_dictionary_words_are_loaded() {
    let (_dir, user) = user_dict();
    fs::create_dir_all(user.parent().unwrap()).unwrap();
    fs::write(&user, "\u{FEFF}Zettelkasten\r\nhapax\r\n\r\nblorft’s\n").unwrap();
    let speller = Speller::load_bundled(user).unwrap();
    assert!(
        flagged(
            &speller,
            "My Zettelkasten holds a hapax, blorft’s and blorft's notes."
        )
        .is_empty()
    );
    // Hunspell casing: a lower-case word is also accepted capitalized and in capitals.
    assert!(flagged(&speller, "Hapax HAPAX ZETTELKASTEN").is_empty());
    // A capitalized word is not accepted in lower case.
    assert_eq!(flagged(&speller, "zettelkasten"), ["zettelkasten"]);
}

// ----------------------------------------------------------------------------------------------------------------
// The bundled dictionary
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn bundled_finds_commonplace_and_flags_teh() {
    assert_eq!(BUNDLED_LANGUAGE, "en_US");
    let (_dir, speller) = bundled();
    let p = "A commonplace book is teh place for quotations.";
    let ranges = speller.check_paragraph(p);
    assert_eq!(&*ranges, &[22..25]);
    assert_eq!(&p[22..25], "teh");
    assert!(flagged(&speller, "commonplace").is_empty());
}

#[test]
fn bundled_handles_case_apostrophes_and_abbreviations() {
    let (_dir, speller) = bundled();
    let p = "Commonplace COMMONPLACE don’t don't Seneca's isn’t, e.g. etc. and Mr. Smith's well-known self-evident co-op.";
    assert_eq!(flagged(&speller, p), Vec::<&str>::new());
}

#[test]
fn ranges_are_byte_ranges_on_char_boundaries() {
    let (_dir, speller) = bundled();
    // SCOWL en_US spells "naive" and "cafe" without diacritics, so the accented forms are flagged too.
    let p = "Naïve café owners — “recieve” the wrod";
    let ranges = speller.check_paragraph(p);
    assert_eq!(&*ranges, &[0..6, 7..12, 27..34, 42..46]);
    assert_eq!(flagged(&speller, p), ["Naïve", "café", "recieve", "wrod"]);
    for r in ranges.iter() {
        assert!(p.is_char_boundary(r.start) && p.is_char_boundary(r.end));
    }
}

#[test]
fn compounds_flag_only_their_misspelled_parts() {
    let (_dir, speller) = bundled();
    assert_eq!(flagged(&speller, "a well-knwon fact"), ["knwon"]);
    assert_eq!(flagged(&speller, "the wrod-tset case"), ["wrod", "tset"]);
}

#[test]
fn skipped_text_is_never_flagged() {
    let (_dir, speller) = bundled();
    let p = "Teh `teh_fn(wrod)` at https://exmaple.org/teh and www.exmaple.com, by jane.doe@exmaple.org, \
             cited [@seneca-letters-13] and [see @smiht, p. 3], tagged #wrod #teh/sub, the 2nd mp3 of \
             COVID-19, a snake_case_wrod, [link text](notes/wrod.md), <span class=\"wrod\">fine</span> &mdash; wrod.";
    assert_eq!(flagged(&speller, p), ["Teh", "wrod"]);
    let fenced = "Before\n```\nfn teh() { wrod }\n```\nAfter wrod";
    assert_eq!(flagged(&speller, fenced), ["wrod"]);
}

#[test]
fn empty_and_punctuation_only_paragraphs_have_no_ranges() {
    let (_dir, speller) = bundled();
    for p in ["", "   ", "— … !?", "\n\n", "1234 5678"] {
        assert!(speller.check_paragraph(p).is_empty(), "{p:?}");
    }
}

#[test]
fn suggestions_are_bounded_and_ranked() {
    let (_dir, speller) = bundled();
    let teh = speller.suggest("teh");
    assert!(!teh.is_empty() && teh.len() <= MAX_SUGGESTIONS, "{teh:?}");
    assert!(teh.iter().take(3).any(|s| s == "the"), "{teh:?}");
    assert!(!teh.iter().any(|s| s == "teh"));

    let recieve = speller.suggest("recieve");
    assert_eq!(
        recieve.first().map(String::as_str),
        Some("receive"),
        "{recieve:?}"
    );

    assert!(speller.suggest("").is_empty());
    assert!(speller.suggest("   ").is_empty());
    assert!(speller.suggest(&"x".repeat(400)).is_empty());
}

#[test]
fn suggestions_keep_typographic_apostrophes() {
    let (_dir, speller) = bundled();
    let curly = speller.suggest("doesn’");
    assert!(curly.iter().any(|s| s == "doesn’t"), "{curly:?}");
    assert!(!curly.iter().any(|s| s.contains('\'')), "{curly:?}");
    let straight = speller.suggest("doesn'");
    assert!(straight.iter().any(|s| s == "doesn't"), "{straight:?}");
}

#[test]
fn capitalized_words_get_capitalized_corrections_first() {
    let (_dir, speller) = bundled();
    let teh = speller.suggest("Teh");
    assert_eq!(teh.first().map(String::as_str), Some("The"), "{teh:?}");
    let recieve = speller.suggest("Recieve");
    assert_eq!(
        recieve.first().map(String::as_str),
        Some("Receive"),
        "{recieve:?}"
    );
    // Names are still found for a capitalized word.
    let seneca = speller.suggest("Senecca");
    assert!(seneca.iter().take(2).any(|s| s == "Seneca"), "{seneca:?}");
    // Words in capitals get suggestions in capitals.
    let upper = speller.suggest("TEH");
    assert!(upper.iter().take(3).any(|s| s == "THE"), "{upper:?}");
    assert!(upper.iter().all(|s| s.to_uppercase() == *s), "{upper:?}");
}

#[test]
fn long_words_get_suggestions_or_none_without_scanning_the_word_list() {
    let (_dir, speller) = bundled();
    // Past the n-gram limit (40 bytes), single edits are still found.
    let word = "counterrevolutionary-internationalizatoin";
    assert!(word.len() > 40);
    let long = speller.suggest(word);
    assert!(
        long.iter()
            .any(|s| s == "counterrevolutionary-internationalization"),
        "{long:?}"
    );
    // Past the suggestion limit (100 bytes) there are none.
    let longest = format!("{word}-{word}-{word}");
    assert!(longest.len() > 100);
    assert!(speller.suggest(&longest).is_empty());
}

#[test]
fn learn_clears_the_cache_when_a_new_word_can_reject_a_compound() {
    // With CHECKCOMPOUNDREP a compound is rejected when a REP variant of it is a word, so adding a word can create a
    // misspelling in a paragraph the cache holds as clean.
    let aff = "SET UTF-8\nCOMPOUNDFLAG X\nCHECKCOMPOUNDREP\nREP 1\nREP x y\n";
    let dic = "2\nfoo/X\nbax/X\n";
    let (_dir, user) = user_dict();
    let speller = Speller::load(aff, dic, user.clone()).unwrap();
    assert!(
        flagged(&speller, "foobax").is_empty(),
        "a compound of two words"
    );
    speller.learn("foobay").unwrap();
    assert_eq!(flagged(&speller, "foobax"), ["foobax"]);
    // The same as a fresh speller that reads the word from the user dictionary.
    let fresh = Speller::load(aff, dic, user).unwrap();
    assert_eq!(flagged(&fresh, "foobax"), ["foobax"]);
}

#[test]
fn suggestions_include_learned_words() {
    let (_dir, speller) = bundled();
    speller.learn("Zettelkasten").unwrap();
    let s = speller.suggest("Zettelkastn");
    assert!(s.iter().any(|w| w == "Zettelkasten"), "{s:?}");
}

// ----------------------------------------------------------------------------------------------------------------
// The paragraph cache
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn unchanged_paragraphs_are_served_from_the_cache() {
    let (_dir, speller) = bundled();
    let p = "The wrod is cached.";
    let first = speller.check_paragraph(p);
    let second = speller.check_paragraph(p);
    assert!(
        Arc::ptr_eq(&first, &second),
        "a cache hit returns the stored ranges"
    );
    // An edited paragraph is a different key.
    let edited = speller.check_paragraph("The wrod is cached!");
    assert!(!Arc::ptr_eq(&first, &edited));
    assert_eq!(&*first, &*edited);
    // Clean paragraphs share one empty result.
    let a = speller.check_paragraph("All good here.");
    let b = speller.check_paragraph("Also good.");
    assert!(a.is_empty() && Arc::ptr_eq(&a, &b));
}

// ----------------------------------------------------------------------------------------------------------------
// Learning words
// ----------------------------------------------------------------------------------------------------------------

#[test]
fn learn_persists_to_the_user_dictionary() {
    let (_dir, user) = user_dict();
    let speller = Speller::load_bundled(user.clone()).unwrap();
    assert_eq!(flagged(&speller, "My Zettelkasten"), ["Zettelkasten"]);

    speller.learn("Zettelkasten").unwrap();
    assert_eq!(fs::read_to_string(&user).unwrap(), "Zettelkasten\n");
    assert!(flagged(&speller, "My Zettelkasten").is_empty());
    assert!(flagged(&speller, "ZETTELKASTEN").is_empty());

    // Learning it again changes nothing.
    speller.learn(" Zettelkasten ").unwrap();
    assert_eq!(fs::read_to_string(&user).unwrap(), "Zettelkasten\n");

    // A second word is appended.
    speller.learn("blorft").unwrap();
    assert_eq!(fs::read_to_string(&user).unwrap(), "Zettelkasten\nblorft\n");

    // A new speller reads them back.
    drop(speller);
    let reloaded = Speller::load_bundled(user).unwrap();
    assert!(flagged(&reloaded, "My Zettelkasten, blorft and Blorft.").is_empty());
}

#[test]
fn learn_invalidates_only_the_paragraphs_it_changes() {
    let (_dir, speller) = bundled();
    let with_word = "Notes in my Zettelkasten grow.";
    let other_misspelling = "Another wrod here.";
    let clean = "Nothing to see here.";
    let with_word_before = speller.check_paragraph(with_word);
    let other_before = speller.check_paragraph(other_misspelling);
    let clean_before = speller.check_paragraph(clean);
    assert_eq!(with_word_before.len(), 1);

    speller.learn("Zettelkasten").unwrap();

    let with_word_after = speller.check_paragraph(with_word);
    assert!(
        with_word_after.is_empty(),
        "the paragraph containing the word is re-checked"
    );
    assert!(Arc::ptr_eq(
        &other_before,
        &speller.check_paragraph(other_misspelling)
    ));
    assert!(Arc::ptr_eq(&clean_before, &speller.check_paragraph(clean)));
}

#[test]
fn learn_invalidates_case_variants_and_compounds() {
    let (_dir, speller) = bundled();
    let upper = "ZETTELKASTEN notes";
    let compound = "a Zettelkasten-style index";
    let sentence_start = "Blorft is new.";
    assert_eq!(flagged(&speller, upper), ["ZETTELKASTEN"]);
    assert_eq!(flagged(&speller, compound), ["Zettelkasten"]);
    assert_eq!(flagged(&speller, sentence_start), ["Blorft"]);

    speller.learn("Zettelkasten").unwrap();
    speller.learn("blorft").unwrap();

    assert!(flagged(&speller, upper).is_empty());
    assert!(flagged(&speller, compound).is_empty());
    assert!(flagged(&speller, sentence_start).is_empty());
}

#[test]
fn learn_accepts_typographic_apostrophes_both_ways() {
    let (_dir, speller) = bundled();
    speller.learn("blorft’s").unwrap();
    assert!(flagged(&speller, "the blorft’s and the blorft's").is_empty());
}

#[test]
fn learn_rejects_anything_but_one_word() {
    let (_dir, user) = user_dict();
    let speller = Speller::load_bundled(user.clone()).unwrap();
    for bad in ["", "   ", "two words", "a/b", "back\\slash", "line\nbreak"] {
        let err = speller.learn(bad).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{bad:?}");
    }
    assert!(!user.exists(), "nothing was written");
}

#[test]
fn learn_failure_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // The user dictionary's parent "directory" is a file, so the append fails.
    let blocker = dir.path().join("dict");
    fs::write(&blocker, "not a directory").unwrap();
    let speller = Speller::load_bundled(blocker.join("user.dic")).unwrap();
    assert!(speller.learn("Zettelkasten").is_err());
    assert_eq!(flagged(&speller, "Zettelkasten"), ["Zettelkasten"]);
}

// ----------------------------------------------------------------------------------------------------------------
// Properties and concurrency
// ----------------------------------------------------------------------------------------------------------------

/// The bundled dictionary parsed once for the read-only property test (parsing takes a while in debug builds).
/// It never learns, so its user dictionary directory is removed right after loading (a static is never dropped, so
/// keeping the guard would leave the directory behind).
fn shared() -> &'static Speller {
    static SPELLER: OnceLock<Speller> = OnceLock::new();
    SPELLER.get_or_init(|| bundled().1)
}

#[test]
fn generated_prose_flags_exactly_the_misspellings() {
    let speller = shared();
    for paragraph in common::prose(7, 20_000) {
        let ranges = speller.check_paragraph(&paragraph.text);
        let mut last_end = 0;
        for r in ranges.iter() {
            assert!(
                r.start >= last_end && r.start < r.end && r.end <= paragraph.text.len(),
                "{ranges:?}"
            );
            assert!(
                paragraph.text.is_char_boundary(r.start) && paragraph.text.is_char_boundary(r.end)
            );
            last_end = r.end;
        }
        let found: Vec<String> = ranges
            .iter()
            .map(|r| paragraph.text[r.clone()].to_lowercase())
            .collect();
        assert_eq!(found, paragraph.misspelled, "in {:?}", paragraph.text);
        // A cached result is identical.
        assert_eq!(&*speller.check_paragraph(&paragraph.text), &*ranges);
    }
}

#[test]
fn concurrent_checks_and_learns_end_consistent() {
    let (dir, user) = user_dict();
    let speller = Arc::new(Speller::load_bundled(user.clone()).unwrap());
    let paragraphs: Arc<Vec<String>> = Arc::new(
        (0..40)
            .map(|i| {
                format!(
                    "Paragraph {i} mentions blorft{} and wrod.",
                    (b'a' + (i % 8) as u8) as char
                )
            })
            .collect(),
    );
    let learned: Vec<String> = (0..8)
        .map(|i| format!("blorft{}", (b'a' + i) as char))
        .collect();

    let barrier = Arc::new(Barrier::new(5));
    let workers: Vec<_> = (0..4)
        .map(|_| {
            let speller = Arc::clone(&speller);
            let paragraphs = Arc::clone(&paragraphs);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                for _ in 0..25 {
                    for p in paragraphs.iter() {
                        let _ = speller.check_paragraph(p);
                    }
                }
            })
        })
        .collect();
    barrier.wait();
    for word in &learned {
        speller.learn(word).unwrap();
    }
    for w in workers {
        w.join().unwrap();
    }

    // Every learned word is accepted everywhere, cached or not, and matches a fresh speller.
    let fresh = Speller::load_bundled(user).unwrap();
    for p in paragraphs.iter() {
        let cached: Vec<Range<usize>> = speller.check_paragraph(p).to_vec();
        let uncached: Vec<Range<usize>> = fresh.check_paragraph(p).to_vec();
        assert_eq!(cached, uncached, "{p}");
        assert_eq!(cached.len(), 1, "only \"wrod\" stays flagged in {p}");
    }
    drop(dir);
}

#[test]
fn learning_while_suggestions_run_keeps_both_consistent() {
    let (_dir, user) = user_dict();
    let speller = Arc::new(Speller::load_bundled(user).unwrap());
    let barrier = Arc::new(Barrier::new(3));
    let suggesters: Vec<_> = (0..2)
        .map(|_| {
            let speller = Arc::clone(&speller);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                for _ in 0..6 {
                    let _ = speller.suggest("Blorftx");
                }
            })
        })
        .collect();
    barrier.wait();
    for word in ["blorft", "Zettelkasten", "hapax"] {
        speller.learn(word).unwrap();
    }
    for s in suggesters {
        s.join().unwrap();
    }
    assert!(flagged(&speller, "Blorft, hapax and Zettelkasten").is_empty());
    let s = speller.suggest("Zettelkastn");
    assert!(s.iter().any(|w| w == "Zettelkasten"), "{s:?}");
}
