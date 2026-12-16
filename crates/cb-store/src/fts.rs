//! The FTS5 query sanitizer and snippet markers (DESIGN §4.4, §5.1).

/// At most this many terms are kept from one user query (bounds the cost of a pasted paragraph).
const MAX_TERMS: usize = 32;

/// User text -> safe FTS5 MATCH expression: every term is double-quoted (inner quotes doubled), the last term gets a
/// prefix `*`, and terms are AND-joined. FTS operators, column filters and parentheses in user text become literals.
/// Returns `None` when the text has no searchable term.
///
/// Terms are the words of `user` separated by whitespace or control characters; a word without any letter, digit or
/// private-use character (pure punctuation, which the `unicode61` tokenizer drops) is skipped, so a quoted phrase is
/// never empty. At most 32 terms are kept.
#[must_use]
pub fn sanitize(user: &str) -> Option<String> {
    let terms = terms(user);
    let last = terms.len().checked_sub(1)?;
    let mut out = String::with_capacity(user.len() + terms.len() * 8);
    for (i, term) in terms.iter().enumerate() {
        if i > 0 {
            out.push_str(" AND ");
        }
        out.push('"');
        out.push_str(&term.replace('"', "\"\""));
        out.push('"');
        if i == last {
            out.push('*');
        }
    }
    Some(out)
}

/// The searchable words of `user` (see [`sanitize`]). Whitespace and control characters separate words: the
/// tokenizer drops control characters anyway, and a NUL inside a quoted FTS5 string ends the query text early (an
/// unterminated string, which is a syntax error).
pub(crate) fn terms(user: &str) -> Vec<&str> {
    user.split(is_separator)
        .filter(|w| w.chars().any(is_token_char))
        .take(MAX_TERMS)
        .collect()
}

/// The words the tokenizer would index from the searchable terms of `user` (runs of letters, digits and private-use
/// characters), Unicode-lowercased: the needles of the plain-text fallback that searches trashed entries.
pub(crate) fn folded_tokens(user: &str) -> Vec<String> {
    terms(user)
        .into_iter()
        .flat_map(|t| t.split(|c: char| !is_token_char(c)))
        .filter(|t| !t.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Characters that separate terms: whitespace and control characters (NUL included).
fn is_separator(c: char) -> bool {
    c.is_whitespace() || c.is_control()
}

/// A character the FTS5 `unicode61` tokenizer keeps in a token: letters, digits and private-use characters.
fn is_token_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '\u{E000}'..='\u{F8FF}')
}

/// Quotes one term as an FTS5 phrase without a prefix star (for exact document-frequency lookups). Control
/// characters become spaces (inside the phrase they would only separate tokens; a NUL would end the query early).
pub(crate) fn quote_phrase(term: &str) -> Option<String> {
    if !term.chars().any(is_token_char) {
        return None;
    }
    let clean: String = term
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    Some(format!("\"{}\"", clean.replace('"', "\"\"")))
}

/// snippet() markers: private-use characters. cb-ui-kit::snippet_highlights strips them into byte ranges, rendered with
/// gpui's StyledText::with_highlights (Label::highlights only takes HighlightsMatch::Prefix/Full strings, not ranges).
pub const SNIPPET_START: char = '\u{E000}';

/// End of a highlighted match in a snippet (see [`SNIPPET_START`]).
pub const SNIPPET_END: char = '\u{E001}';

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rusqlite::Connection;

    use super::*;

    fn fts_table() -> Connection {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "CREATE VIRTUAL TABLE t USING fts5(a, b, tokenize = 'porter unicode61 remove_diacritics 2', prefix = '2 3');
             INSERT INTO t(a, b) VALUES ('Seneca on the shortness of life', 'NEAR the AND OR NOT \"quoted\" stoic');
             INSERT INTO t(a, b) VALUES ('Café naïve résumé', 'col:on (parens) * star ^ caret');",
        )
        .expect("fts table");
        conn
    }

    fn run(conn: &Connection, m: &str) -> rusqlite::Result<i64> {
        conn.query_row("SELECT count(*) FROM t WHERE t MATCH ?1", [m], |r| r.get(0))
    }

    #[test]
    fn quotes_every_term_and_prefixes_the_last() {
        assert_eq!(
            sanitize("seneca short").as_deref(),
            Some("\"seneca\" AND \"short\"*")
        );
        assert_eq!(
            sanitize("say \"hi\"").as_deref(),
            Some("\"say\" AND \"\"\"hi\"\"\"*")
        );
        assert_eq!(sanitize("   "), None);
        assert_eq!(sanitize("!!! -- ..."), None);
        assert_eq!(sanitize(""), None);
    }

    #[test]
    fn operators_and_column_filters_are_literals() {
        let conn = fts_table();
        for q in [
            "NEAR(a b)",
            "a OR b",
            "NOT",
            "col:on",
            "(parens)",
            "*",
            "^caret",
            "a:b:c",
            "\"",
            "\"\"",
            "AND",
            "seneca NEAR",
            "-x",
            "+y",
            "{a b}",
            "a : b",
        ] {
            if let Some(m) = sanitize(q) {
                run(&conn, &m).unwrap_or_else(|e| panic!("{q:?} -> {m:?}: {e}"));
            }
        }
        // Porter stems both the index ("shortness" -> "short") and the query term, so a prefix matches as long as
        // it is a prefix of the stem.
        let m = sanitize("shor").expect("term");
        assert_eq!(
            run(&conn, &m).expect("match"),
            1,
            "the last term is a prefix"
        );
        let m = sanitize("sene").expect("term");
        assert_eq!(
            run(&conn, &m).expect("match"),
            1,
            "the last term is a prefix"
        );
        let m = sanitize("seneca\0AND\u{1}stoi").expect("terms");
        assert_eq!(
            m, "\"seneca\" AND \"AND\" AND \"stoi\"*",
            "control characters separate terms"
        );
        assert_eq!(run(&conn, &m).expect("match"), 1);
        assert_eq!(quote_phrase("a\0b").as_deref(), Some("\"a b\""));
        assert_eq!(quote_phrase("--"), None);
        let m = sanitize("cafe").expect("term");
        assert_eq!(run(&conn, &m).expect("match"), 1, "diacritics are folded");
        let m = sanitize("NEAR stoic").expect("term");
        assert_eq!(run(&conn, &m).expect("match"), 1, "NEAR is a word");
    }

    #[test]
    fn term_count_is_bounded() {
        let many = "word ".repeat(100);
        let m = sanitize(&many).expect("terms");
        assert_eq!(m.matches("AND").count(), MAX_TERMS - 1);
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 512, .. ProptestConfig::default() })]

        #[test]
        fn never_an_fts_syntax_error(s in any::<String>()) {
            let conn = fts_table();
            if let Some(m) = sanitize(&s) {
                prop_assert!(run(&conn, &m).is_ok(), "{s:?} -> {m:?}");
            }
        }

        #[test]
        fn never_an_fts_syntax_error_with_operator_soup(
            parts in proptest::collection::vec(
                prop_oneof![
                    Just("\"".to_owned()), Just("NEAR".to_owned()), Just("*".to_owned()), Just(":".to_owned()),
                    Just("(".to_owned()), Just(")".to_owned()), Just("AND".to_owned()), Just("OR".to_owned()),
                    Just("NOT".to_owned()), Just("^".to_owned()), Just("{".to_owned()), Just("}".to_owned()),
                    Just("-".to_owned()), Just("+".to_owned()), Just(" ".to_owned()), Just("\u{E000}".to_owned()),
                    Just("\u{301}".to_owned()), Just("é".to_owned()), "[a-z]{1,4}", any::<char>().prop_map(String::from),
                ],
                0..24,
            )
        ) {
            let s: String = parts.concat();
            let conn = fts_table();
            if let Some(m) = sanitize(&s) {
                prop_assert!(run(&conn, &m).is_ok(), "{s:?} -> {m:?}");
            }
        }
    }
}
