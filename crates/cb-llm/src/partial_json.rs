//! Incremental extraction of one top-level JSON string field from a streaming structured output (DESIGN §4.7), used by
//! `Scheduler::structured_streaming` (e.g. the `"rewrite"` field).

/// Incremental extractor for one top-level string field; handles escapes (including `\uXXXX` and surrogate pairs)
/// split across chunks.
///
/// Text before the root `{` (a code fence, say) is skipped. Only a key of the root object counts: the same name inside
/// a nested object or array, or as a string value, is ignored. The first occurrence wins; everything after its closing
/// quote is ignored. A lone or mismatched surrogate decodes to U+FFFD.
#[derive(Clone, Debug)]
pub struct PartialJsonString {
    field: &'static str,
    scan: Scan,
    /// Nesting depth outside strings; the root object is depth 1.
    depth: u32,
    /// At depth 1: the next string is a key.
    expect_key: bool,
    /// At depth 1: a `:` was seen and the value has not started yet.
    awaiting_value: bool,
    /// The most recent root key equals `field` (its value is the target when it is a string).
    key_matches: bool,
    /// The root key being read.
    key: String,
    /// A decoded high surrogate waiting for its low half.
    high_surrogate: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Key,
    Target,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scan {
    /// Before the root `{`.
    Preamble,
    /// Inside the root value, outside any string.
    Code,
    Str(Role),
    Escape(Role),
    Unicode {
        role: Role,
        digits: u8,
        value: u32,
    },
    /// The target string closed, or the root object ended.
    Done,
}

impl PartialJsonString {
    /// An extractor for the top-level string field named `field`.
    #[must_use]
    pub fn new(field: &'static str) -> Self {
        Self {
            field,
            scan: Scan::Preamble,
            depth: 0,
            expect_key: false,
            awaiting_value: false,
            key_matches: false,
            key: String::new(),
            high_surrogate: None,
        }
    }

    /// Feeds the next chunk of raw model output; returns the newly decoded text of the field, if any.
    pub fn push(&mut self, chunk: &str) -> Option<String> {
        let mut out = String::new();
        for c in chunk.chars() {
            if self.scan == Scan::Done {
                break;
            }
            self.step(c, &mut out);
        }
        (!out.is_empty()).then_some(out)
    }

    /// Whether the target string has been read completely.
    #[cfg(test)]
    pub(crate) fn is_complete(&self) -> bool {
        self.scan == Scan::Done
    }

    fn step(&mut self, c: char, out: &mut String) {
        match self.scan {
            Scan::Done => {}
            Scan::Preamble => {
                if c == '{' {
                    self.depth = 1;
                    self.expect_key = true;
                    self.scan = Scan::Code;
                }
            }
            Scan::Code => self.code(c),
            Scan::Str(role) => match c {
                '"' => {
                    self.flush_surrogate(role, out);
                    self.end_string(role);
                }
                '\\' => self.scan = Scan::Escape(role),
                c => {
                    self.flush_surrogate(role, out);
                    self.emit(role, c, out);
                }
            },
            Scan::Escape(role) => {
                if c == 'u' {
                    self.scan = Scan::Unicode {
                        role,
                        digits: 0,
                        value: 0,
                    };
                    return;
                }
                self.flush_surrogate(role, out);
                let decoded = match c {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    // `"`, `\`, `/` and (leniently) anything else stand for themselves.
                    other => other,
                };
                self.emit(role, decoded, out);
                self.scan = Scan::Str(role);
            }
            Scan::Unicode {
                role,
                digits,
                value,
            } => match c.to_digit(16) {
                Some(d) => {
                    let value = value * 16 + d;
                    if digits + 1 < 4 {
                        self.scan = Scan::Unicode {
                            role,
                            digits: digits + 1,
                            value,
                        };
                    } else {
                        self.scan = Scan::Str(role);
                        // Four hex digits fit in a u16.
                        self.code_unit(role, value as u16, out);
                    }
                }
                None => {
                    // A malformed escape: replace it and read `c` as ordinary string content.
                    self.flush_surrogate(role, out);
                    self.emit(role, char::REPLACEMENT_CHARACTER, out);
                    self.scan = Scan::Str(role);
                    self.step(c, out);
                }
            },
        }
    }

    /// Outside strings: track nesting, root keys and the start of the target value.
    fn code(&mut self, c: char) {
        match c {
            '"' => {
                let role = if self.depth == 1 && self.expect_key {
                    self.key.clear();
                    Role::Key
                } else if self.depth == 1 && self.awaiting_value && self.key_matches {
                    Role::Target
                } else {
                    Role::Other
                };
                if self.depth == 1 {
                    self.awaiting_value = false;
                }
                self.scan = Scan::Str(role);
            }
            '{' | '[' => {
                if self.depth == 1 {
                    self.awaiting_value = false;
                }
                self.depth += 1;
            }
            '}' | ']' => {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 {
                    self.scan = Scan::Done;
                }
            }
            ':' if self.depth == 1 => {
                self.expect_key = false;
                self.awaiting_value = true;
            }
            ',' if self.depth == 1 => {
                self.expect_key = true;
                self.awaiting_value = false;
                self.key_matches = false;
            }
            c if self.depth == 1 && self.awaiting_value && !c.is_whitespace() => {
                // A number, `true`, `false` or `null`: not the target string.
                self.awaiting_value = false;
            }
            _ => {}
        }
    }

    fn end_string(&mut self, role: Role) {
        match role {
            Role::Key => {
                self.key_matches = self.key == self.field;
                self.expect_key = false;
                self.scan = Scan::Code;
            }
            Role::Target => self.scan = Scan::Done,
            Role::Other => self.scan = Scan::Code,
        }
    }

    fn emit(&mut self, role: Role, c: char, out: &mut String) {
        match role {
            Role::Key => self.key.push(c),
            Role::Target => out.push(c),
            Role::Other => {}
        }
    }

    /// A lone high surrogate followed by anything but its low half becomes U+FFFD.
    fn flush_surrogate(&mut self, role: Role, out: &mut String) {
        if self.high_surrogate.take().is_some() {
            self.emit(role, char::REPLACEMENT_CHARACTER, out);
        }
    }

    fn code_unit(&mut self, role: Role, unit: u16, out: &mut String) {
        match unit {
            0xD800..=0xDBFF => {
                self.flush_surrogate(role, out);
                self.high_surrogate = Some(unit);
            }
            0xDC00..=0xDFFF => match self.high_surrogate.take() {
                Some(high) => {
                    let code =
                        0x10000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00);
                    self.emit(
                        role,
                        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER),
                        out,
                    );
                }
                None => self.emit(role, char::REPLACEMENT_CHARACTER, out),
            },
            unit => {
                self.flush_surrogate(role, out);
                self.emit(
                    role,
                    char::from_u32(u32::from(unit)).unwrap_or(char::REPLACEMENT_CHARACTER),
                    out,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn run(field: &'static str, chunks: &[&str]) -> String {
        let mut p = PartialJsonString::new(field);
        chunks.iter().filter_map(|c| p.push(c)).collect()
    }

    /// JSON-escapes `s` with every non-ASCII character as `\uXXXX` (surrogate pairs above the BMP).
    fn ascii_escape(s: &str) -> String {
        let mut out = String::from("\"");
        for c in s.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
                c => {
                    let mut buf = [0u16; 2];
                    for unit in c.encode_utf16(&mut buf) {
                        out.push_str(&format!("\\u{unit:04X}"));
                    }
                }
            }
        }
        out.push('"');
        out
    }

    /// Splits `s` at the given character positions (sorted, deduplicated, in range).
    fn split_at_chars(s: &str, cuts: &[usize]) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        let mut cuts: Vec<usize> = cuts.iter().map(|c| c % (chars.len() + 1)).collect();
        cuts.sort_unstable();
        cuts.dedup();
        let mut parts = Vec::new();
        let mut start = 0;
        for cut in cuts {
            parts.push(chars[start..cut].iter().collect());
            start = cut;
        }
        parts.push(chars[start..].iter().collect());
        parts
    }

    #[test]
    fn extracts_the_root_field_across_chunks() {
        let doc = r#"{"kind": "thought", "rewrite": "Hello, \"world\"\n", "ok": true}"#;
        for i in 0..doc.len() {
            let (a, b) = doc.split_at(i);
            assert_eq!(
                run("rewrite", &[a, b]),
                "Hello, \"world\"\n",
                "split at {i}"
            );
        }
        let chars: Vec<String> = doc.chars().map(String::from).collect();
        let refs: Vec<&str> = chars.iter().map(String::as_str).collect();
        assert_eq!(run("rewrite", &refs), "Hello, \"world\"\n");
    }

    #[test]
    fn ignores_nested_keys_values_and_preamble() {
        let doc = r#"```json
{"nested": {"rewrite": "no"}, "list": ["rewrite", {"rewrite": "no"}], "label": "rewrite", "n": 3,
 "rewrite": "yes", "rewrite": "second"}
```"#;
        assert_eq!(run("rewrite", &[doc]), "yes");
        assert_eq!(run("missing", &[doc]), "");
        // A non-string value for the field yields nothing.
        assert_eq!(run("rewrite", &[r#"{"rewrite": 12, "x": "y"}"#]), "");
        assert_eq!(run("rewrite", &[r#"{"rewrite": null}"#]), "");
    }

    #[test]
    fn unicode_escapes_and_surrogates_split_anywhere() {
        let doc = r#"{"rewrite": "caf\u00e9 \ud83d\ude00 \ud83d x \ude00 \u12"}"#;
        // A lone high surrogate, a lone low surrogate and the malformed `\u12"` each become U+FFFD; the `"` that cut
        // the malformed escape short is then read as the closing quote.
        let expected = "café 😀 \u{FFFD} x \u{FFFD} \u{FFFD}";
        let whole = run("rewrite", &[doc]);
        assert_eq!(whole, expected);
        for i in 0..doc.len() {
            if !doc.is_char_boundary(i) {
                continue;
            }
            let (a, b) = doc.split_at(i);
            assert_eq!(run("rewrite", &[a, b]), whole, "split at {i}");
        }
    }

    #[test]
    fn reports_completion() {
        let mut p = PartialJsonString::new("rewrite");
        assert_eq!(p.push(r#"{"rewrite": "ab"#), Some("ab".into()));
        assert!(!p.is_complete());
        assert_eq!(p.push(r#"c", "more": "x"}"#), Some("c".into()));
        assert!(p.is_complete());
        assert_eq!(p.push("ignored"), None);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        /// serde_json escaping (raw non-ASCII), any split points: the deltas concatenate to the original text.
        #[test]
        fn fuzz_serde_escaped(s in "\\PC*|[\"\\\\\\n\\t\\u{0}-\\u{1f}é😀]*", cuts in proptest::collection::vec(0usize..400, 0..12)) {
            let value = serde_json::to_string(&s).unwrap();
            let doc = format!(r#"{{"before": {{"rewrite": "decoy"}}, "arr": ["rewrite"], "rewrite": {value}, "after": "z"}}"#);
            let parts = split_at_chars(&doc, &cuts);
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            prop_assert_eq!(run("rewrite", &refs), s);
        }

        /// ASCII-only escaping (`\uXXXX` with surrogate pairs), any split points.
        #[test]
        fn fuzz_ascii_escaped(s in "\\PC*", cuts in proptest::collection::vec(0usize..600, 0..16)) {
            let doc = format!(r#"{{"rewrite": {}, "tail": [1, 2, {{"rewrite": "x"}}]}}"#, ascii_escape(&s));
            let parts = split_at_chars(&doc, &cuts);
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            prop_assert_eq!(run("rewrite", &refs), s);
        }
    }
}
