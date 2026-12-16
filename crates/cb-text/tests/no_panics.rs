//! Every public function is total: arbitrary Unicode input never panics, and every returned range is a valid
//! `char`-boundary range of the input (the crate-wide guarantee in `lib.rs`).

use std::ops::Range;

use cb_text::{capture, cite, md, query, tokens};
use cb_types::Timestamp;
use proptest::prelude::*;

fn valid(text: &str, r: &Range<usize>) -> bool {
    r.start <= r.end
        && r.end <= text.len()
        && text.is_char_boundary(r.start)
        && text.is_char_boundary(r.end)
}

/// Arbitrary strings, biased toward the characters the parsers care about.
fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        any::<String>(),
        r"[\x00-\x7F]{0,80}",
        r"[\[\]()@#:;!?>*+\-`~_\\“”‘’„«»\x22' \n\r\t0-9a-zé—…\u{0301}\u{FEFF}\u{200B}🙂]{0,80}",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn capture_is_total(raw in text()) {
        let p = capture::parse_capture(&raw);
        prop_assert_eq!(&p.text, &raw);
        if let Some(q) = &p.quote_span {
            prop_assert!(valid(&raw, q));
        }
        for c in &p.chips {
            prop_assert!(valid(&raw, &c.span));
        }
        let _ = capture::heuristic_kind(&raw);
        let n = capture::normalize_for_dupe(&raw);
        prop_assert_eq!(capture::normalize_for_dupe(&n), n);
    }

    #[test]
    fn query_is_total(raw in text(), secs in -100_000_000_000i64..200_000_000_000) {
        let now = Timestamp::from_second(secs).unwrap_or(Timestamp::UNIX_EPOCH);
        let (q, chips) = query::parse_query(&raw, now);
        for c in &chips {
            prop_assert!(valid(&raw, &c.span));
        }
        let _ = query::render_query(&q);
        let (q, _) = query::parse_query(&raw, Timestamp::MIN);
        let _ = query::render_query(&q);
        let (q, _) = query::parse_query(&raw, Timestamp::MAX);
        let _ = query::render_query(&q);
    }

    #[test]
    fn cite_is_total(a in text(), w in text(), l in text(), y in any::<Option<i32>>(), t in text()) {
        let key = cite::base_key(Some(&a), Some(&w), Some(&l), y, &t);
        prop_assert!(key.len() <= 40 && key.starts_with(|c: char| c.is_ascii_lowercase()));
    }

    #[test]
    fn md_is_total(raw in text(), offset in 0usize..200) {
        for h in md::outline(&raw) {
            prop_assert!(h.offset <= raw.len() && raw.is_char_boundary(h.offset));
        }
        prop_assert!(valid(&raw, &md::paragraph_at(&raw, offset)));
        for p in md::paragraphs(&raw) {
            prop_assert!(valid(&raw, &p));
        }
        for (_, r) in md::cite_keys(&raw) {
            prop_assert!(valid(&raw, &r));
        }
        for (_, r) in md::entry_links(&raw) {
            prop_assert!(valid(&raw, &r));
        }
        let _ = md::counts(&raw);
        prop_assert!(!md::strip_markup(&raw).contains('\0'));
        for line in raw.split('\n') {
            if let Some(md::ListContinuation::EndList { marker }) = md::list_continuation(line) {
                prop_assert!(valid(line, &marker));
            }
        }
        if let Some(md::ListContinuation::EndList { marker }) = md::list_continuation(&raw) {
            prop_assert!(valid(&raw, &marker));
        }
    }

    #[test]
    fn tokens_are_total(raw in text(), lang in prop_oneof![
        Just(String::new()), Just("en".to_owned()), Just("de-AT".to_owned()), Just("fr".to_owned()),
        Just("es".to_owned()), Just("it".to_owned()), Just("pt_BR".to_owned()), Just("nl".to_owned()), any::<String>(),
    ]) {
        for w in tokens::words(&raw) {
            prop_assert!(!w.is_empty());
        }
        let _ = tokens::content_words(&raw, &lang);
        let _ = tokens::expand_contractions(&raw, &lang);
        prop_assert!(!tokens::stopwords(&lang).is_empty());
    }
}
