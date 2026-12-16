//! A small Rust lexer, token trees and a canonical token joiner for the source checks (`check-contracts`, the call-site
//! guards and the bench guard's grep check). xtask depends only on anyhow, serde and serde_json, so there is no `syn`:
//! this is deliberately lenient. It never fails: unterminated literals run to the end of the file, a stray closing
//! delimiter is dropped and unclosed groups are closed at the end.
//!
//! Comments (doc comments included) are dropped; literals are kept verbatim.

/// What a [`Token`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// An identifier or keyword (raw identifiers keep their `r#`).
    Ident,
    /// `'a`, `'static`, `'_` (also loop labels).
    Lifetime,
    /// A string, byte string, raw string, character, byte or number literal, verbatim.
    Literal,
    /// Punctuation, including the delimiters while the stream is flat.
    Punct,
}

/// One token with the 1-based line it starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub(crate) kind: Kind,
    pub(crate) text: String,
    pub(crate) line: usize,
}

impl Token {
    pub(crate) fn new(kind: Kind, text: &str, line: usize) -> Self {
        Self {
            kind,
            text: text.to_string(),
            line,
        }
    }

    pub(crate) fn punct(text: &str) -> Self {
        Self::new(Kind::Punct, text, 0)
    }

    /// True for the punctuation `text`.
    pub(crate) fn is(&self, text: &str) -> bool {
        self.kind == Kind::Punct && self.text == text
    }

    /// True for the identifier (or keyword) `text`.
    pub(crate) fn is_ident(&self, text: &str) -> bool {
        self.kind == Kind::Ident && self.text == text
    }

    fn is_wordlike(&self) -> bool {
        matches!(self.kind, Kind::Ident | Kind::Lifetime | Kind::Literal)
    }

    fn is_open(&self) -> bool {
        self.kind == Kind::Punct && matches!(self.text.as_str(), "(" | "[" | "{")
    }

    fn is_close(&self) -> bool {
        self.kind == Kind::Punct && matches!(self.text.as_str(), ")" | "]" | "}")
    }
}

/// A delimiter pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Delim {
    Paren,
    Bracket,
    Brace,
}

impl Delim {
    pub(crate) fn open(self) -> &'static str {
        match self {
            Self::Paren => "(",
            Self::Bracket => "[",
            Self::Brace => "{",
        }
    }

    pub(crate) fn close(self) -> &'static str {
        match self {
            Self::Paren => ")",
            Self::Bracket => "]",
            Self::Brace => "}",
        }
    }

    fn from_open(text: &str) -> Option<Self> {
        match text {
            "(" => Some(Self::Paren),
            "[" => Some(Self::Bracket),
            "{" => Some(Self::Brace),
            _ => None,
        }
    }

    fn from_close(text: &str) -> Option<Self> {
        match text {
            ")" => Some(Self::Paren),
            "]" => Some(Self::Bracket),
            "}" => Some(Self::Brace),
            _ => None,
        }
    }
}

/// A delimited group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Group {
    pub(crate) delim: Delim,
    /// Line of the opening delimiter.
    pub(crate) line: usize,
    pub(crate) trees: Vec<Tree>,
}

/// A token tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tree {
    Token(Token),
    Group(Group),
}

impl Tree {
    pub(crate) fn token(&self) -> Option<&Token> {
        match self {
            Self::Token(t) => Some(t),
            Self::Group(_) => None,
        }
    }

    pub(crate) fn group(&self) -> Option<&Group> {
        match self {
            Self::Group(g) => Some(g),
            Self::Token(_) => None,
        }
    }

    /// True for the punctuation token `text`.
    pub(crate) fn is(&self, text: &str) -> bool {
        self.token().is_some_and(|t| t.is(text))
    }

    /// True for the identifier token `text`.
    pub(crate) fn is_ident(&self, text: &str) -> bool {
        self.token().is_some_and(|t| t.is_ident(text))
    }

    /// The identifier's text, if this is an identifier token.
    pub(crate) fn ident(&self) -> Option<&str> {
        self.token()
            .filter(|t| t.kind == Kind::Ident)
            .map(|t| t.text.as_str())
    }

    /// The group, if this is a group with `delim`.
    pub(crate) fn group_of(&self, delim: Delim) -> Option<&Group> {
        self.group().filter(|g| g.delim == delim)
    }

    /// The line the tree starts on.
    pub(crate) fn line(&self) -> usize {
        match self {
            Self::Token(t) => t.line,
            Self::Group(g) => g.line,
        }
    }
}

/// Lexes `src` into token trees.
pub(crate) fn lex(src: &str) -> Vec<Tree> {
    trees(tokenize(src))
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Lexes `src` into a flat token stream (delimiters are punctuation tokens).
pub(crate) fn tokenize(src: &str) -> Vec<Token> {
    let chars: Vec<char> = src.chars().collect();
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line += 1;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && at(i + 1) == '*' {
            let mut depth = 0usize;
            while i < chars.len() {
                if chars[i] == '/' && at(i + 1) == '*' {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && at(i + 1) == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if chars[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
            continue;
        }
        let start = i;
        let start_line = line;
        let kind;
        if is_ident_start(c) {
            if let Some(end) = prefixed_literal(&chars, i) {
                i = end;
                kind = Kind::Literal;
            } else {
                if c == 'r' && at(i + 1) == '#' && is_ident_start(at(i + 2)) {
                    i += 2;
                }
                while i < chars.len() && is_ident_continue(chars[i]) {
                    i += 1;
                }
                kind = Kind::Ident;
            }
        } else if c.is_ascii_digit() {
            i = number_end(&chars, i);
            kind = Kind::Literal;
        } else if c == '"' {
            i = string_end(&chars, i);
            kind = Kind::Literal;
        } else if c == '\'' {
            if let Some(end) = char_literal_end(&chars, i) {
                i = end;
                kind = Kind::Literal;
            } else if is_ident_start(at(i + 1)) {
                i += 1;
                while i < chars.len() && is_ident_continue(chars[i]) {
                    i += 1;
                }
                kind = Kind::Lifetime;
            } else {
                i += 1;
                kind = Kind::Punct;
            }
        } else {
            let three: String = chars[i..chars.len().min(i + 3)].iter().collect();
            let len = if three == "..." || three == "..=" {
                3
            } else if matches!(
                three.get(..2).unwrap_or(""),
                "::" | "->" | "=>" | ".." | "==" | "!="
            ) {
                2
            } else {
                1
            };
            i += len;
            kind = Kind::Punct;
        }
        let text: String = chars[start..i].iter().collect();
        line += text.matches('\n').count();
        out.push(Token {
            kind,
            text,
            line: start_line,
        });
    }
    out
}

/// End of a literal that starts with a prefix letter at `i` (`b'x'`, `b".."`, `c".."`, `r".."`, `r#".."#`, `br".."`,
/// `cr".."`), or `None` when the letter starts an identifier.
fn prefixed_literal(chars: &[char], i: usize) -> Option<usize> {
    let at = |j: usize| chars.get(j).copied().unwrap_or('\0');
    match (at(i), at(i + 1)) {
        ('b', '\'') => char_literal_end(chars, i + 1),
        ('b' | 'c', '"') => Some(string_end(chars, i + 1)),
        ('r', '"' | '#') => raw_string_end(chars, i),
        ('b' | 'c', 'r') if matches!(at(i + 2), '"' | '#') => raw_string_end(chars, i + 1),
        _ => None,
    }
}

/// End of a raw string whose `r` is at `i`; `None` if it is not one (for example the raw identifier `r#type`).
fn raw_string_end(chars: &[char], i: usize) -> Option<usize> {
    let mut j = i + 1;
    let mut hashes = 0;
    while chars.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    if chars.get(j) != Some(&'"') {
        return None;
    }
    j += 1;
    while j < chars.len() {
        if chars[j] == '"' && (1..=hashes).all(|k| chars.get(j + k) == Some(&'#')) {
            return Some(j + 1 + hashes);
        }
        j += 1;
    }
    Some(chars.len())
}

/// End of the string literal whose opening quote is at `i`.
fn string_end(chars: &[char], i: usize) -> usize {
    let mut j = i + 1;
    while j < chars.len() {
        match chars[j] {
            '\\' => j += 2,
            '"' => return j + 1,
            _ => j += 1,
        }
    }
    chars.len()
}

/// End of the character literal whose quote is at `i`, or `None` for a lifetime.
fn char_literal_end(chars: &[char], i: usize) -> Option<usize> {
    match chars.get(i + 1) {
        Some('\\') => {
            let mut j = i + 3;
            while j < chars.len() && chars[j] != '\'' && chars[j] != '\n' {
                j += 1;
            }
            Some((j + 1).min(chars.len()))
        }
        Some(_) if chars.get(i + 2) == Some(&'\'') => Some(i + 3),
        _ => None,
    }
}

fn number_end(chars: &[char], i: usize) -> usize {
    let hex = chars.get(i) == Some(&'0') && matches!(chars.get(i + 1), Some('x' | 'X'));
    let mut j = i;
    while j < chars.len() {
        let c = chars[j];
        let next_digit = chars.get(j + 1).is_some_and(char::is_ascii_digit);
        let exponent_sign =
            matches!(c, '+' | '-') && !hex && matches!(chars[j - 1], 'e' | 'E') && next_digit;
        if is_ident_continue(c) || (c == '.' && next_digit) || exponent_sign {
            j += 1;
        } else {
            break;
        }
    }
    j
}

/// Builds token trees from a flat stream.
pub(crate) fn trees(tokens: Vec<Token>) -> Vec<Tree> {
    let mut stack: Vec<(Delim, usize, Vec<Tree>)> = Vec::new();
    let mut top: Vec<Tree> = Vec::new();
    for tok in tokens {
        if tok.kind == Kind::Punct {
            if let Some(delim) = Delim::from_open(&tok.text) {
                stack.push((delim, tok.line, std::mem::take(&mut top)));
                continue;
            }
            if let Some(delim) = Delim::from_close(&tok.text) {
                if !stack.iter().any(|(d, _, _)| *d == delim) {
                    continue; // stray closing delimiter
                }
                while let Some((d, line, parent)) = stack.pop() {
                    let inner = std::mem::replace(&mut top, parent);
                    top.push(Tree::Group(Group {
                        delim: d,
                        line,
                        trees: inner,
                    }));
                    if d == delim {
                        break;
                    }
                }
                continue;
            }
        }
        top.push(Tree::Token(tok));
    }
    while let Some((d, line, parent)) = stack.pop() {
        let inner = std::mem::replace(&mut top, parent);
        top.push(Tree::Group(Group {
            delim: d,
            line,
            trees: inner,
        }));
    }
    top
}

/// Flattens trees back into tokens (delimiters as punctuation).
pub(crate) fn flatten(trees: &[Tree]) -> Vec<Token> {
    let mut out = Vec::new();
    flatten_into(trees, &mut out);
    out
}

fn flatten_into(trees: &[Tree], out: &mut Vec<Token>) {
    for tree in trees {
        match tree {
            Tree::Token(t) => out.push(t.clone()),
            Tree::Group(g) => {
                out.push(Token::new(Kind::Punct, g.delim.open(), g.line));
                flatten_into(&g.trees, out);
                out.push(Token::new(Kind::Punct, g.delim.close(), g.line));
            }
        }
    }
}

const KEYWORDS: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "yield",
];

/// Keywords after which `(` keeps a space (`fn(`, `pub(` and `Self(` do not).
const SPACED_BEFORE_PAREN: &[&str] = &[
    "as", "dyn", "else", "for", "if", "impl", "in", "let", "match", "move", "mut", "ref", "return",
    "where", "while",
];

pub(crate) fn is_keyword(word: &str) -> bool {
    KEYWORDS.contains(&word)
}

fn is_plain_ident(t: &Token) -> bool {
    t.kind == Kind::Ident && !is_keyword(&t.text)
}

/// Joins tree text canonically (see [`join_tokens`]).
pub(crate) fn join(trees: &[Tree]) -> String {
    join_tokens(&flatten(trees))
}

/// Joins tokens with canonical spacing, close to rustfmt's single-line style: `pub fn f<T: A + B>(x: &'a [T]) -> Vec<T>;`,
/// `#[derive(Clone)] pub struct S { pub a: u32, .. }`. A trailing comma before a closing delimiter or `>` is dropped.
/// Only the token sequence matters, so any layout of the same tokens gives the same text.
pub(crate) fn join_tokens(tokens: &[Token]) -> String {
    let toks: Vec<&Token> = tokens
        .iter()
        .enumerate()
        .filter(|(i, t)| {
            !(t.is(",") && tokens.get(i + 1).is_some_and(|n| n.is_close() || n.is(">")))
        })
        .map(|(_, t)| t)
        .collect();
    // A brace group right after `::` (a use tree) has no inner padding: `a::{b, c}`.
    // `<` / `>` after a literal (or after such an operator) compare or shift (`1 << 2`); elsewhere they are generics.
    let mut tight = vec![false; toks.len()];
    let mut op = vec![false; toks.len()];
    let mut open: Vec<usize> = Vec::new();
    for (i, tok) in toks.iter().enumerate() {
        if tok.is("{") {
            tight[i] = i > 0 && toks[i - 1].is("::");
            open.push(i);
        } else if tok.is("}") {
            if let Some(o) = open.pop() {
                tight[i] = tight[o];
            }
        } else if (tok.is("<") || tok.is(">")) && i > 0 {
            let prev = toks[i - 1];
            op[i] = prev.kind == Kind::Literal || (prev.text == tok.text && op[i - 1]);
        }
    }
    let mut out = String::new();
    for (i, tok) in toks.iter().enumerate() {
        if i > 0 && space_between(&toks, &tight, &op, i) {
            out.push(' ');
        }
        out.push_str(&tok.text);
    }
    out
}

fn space_between(t: &[&Token], tight: &[bool], op: &[bool], i: usize) -> bool {
    let p = t[i - 1];
    let n = t[i];
    let before_p = i.checked_sub(2).map(|j| t[j]);
    if op[i] {
        return !(op[i - 1] && p.text == n.text);
    }
    if op[i - 1] {
        return true;
    }
    // Delimiters.
    if p.is("(") || p.is("[") {
        return false;
    }
    if n.is(")") || n.is("]") {
        return false;
    }
    if p.is("{") {
        return !n.is("}") && !tight[i - 1];
    }
    if n.is("}") {
        return !tight[i];
    }
    // Separators.
    if n.is(",") || n.is(";") || n.is(":") || n.is(".") {
        return false;
    }
    if n.is("?") {
        return !(p.is_wordlike() || p.is_close() || p.is(">"));
    }
    // Tokens that bind to what follows.
    if p.is(".") || p.is("?") || p.is("#") || p.is("::") || p.is("&") || p.is("<") {
        return false;
    }
    if p.is("!") {
        let bang = before_p.is_some_and(is_plain_ident);
        return bang && (n.kind == Kind::Ident || n.is("{"));
    }
    if n.is("::") {
        return !(p.kind == Kind::Ident || p.kind == Kind::Lifetime || p.is(">"));
    }
    if n.is("!") {
        return !is_plain_ident(p);
    }
    if n.is("{") {
        return true;
    }
    if n.is("(") {
        let ident = p.kind == Kind::Ident && !SPACED_BEFORE_PAREN.contains(&p.text.as_str());
        return !(ident || p.is_close() || p.is(">"));
    }
    if n.is("[") {
        return !(is_plain_ident(p) || p.is_close() || p.is(">"));
    }
    if n.is("<") {
        return p.kind != Kind::Ident;
    }
    if n.is(">") {
        return false;
    }
    if n.is("..") || n.is("..=") {
        return !(p.is_wordlike() || p.is_close());
    }
    if p.is("..") || p.is("..=") {
        return !(n.is_wordlike() || n.is_open());
    }
    if p.is("*") || p.is("-") {
        let unary = before_p.is_none_or(|b| b.kind == Kind::Punct && !b.is_close() && !b.is(">"));
        return !unary;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canon(src: &str) -> String {
        join(&lex(src))
    }

    #[test]
    fn comments_are_dropped_and_literals_kept() {
        let toks =
            tokenize("/// doc\nfn a() { /* x /* nested */ y */ \"s // not a comment\" } // tail");
        let texts: Vec<&str> = toks.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            texts,
            ["fn", "a", "(", ")", "{", "\"s // not a comment\"", "}"]
        );
        assert_eq!(toks[0].line, 2);
    }

    #[test]
    fn literal_forms() {
        let src = r####"r#"raw "quoted""# br"b" b'x' '\'' '\u{1F600}' 'a' 'life c"c" 1.5e-3 0x1F r#type 0..10"####;
        let toks = tokenize(src);
        let kinds: Vec<(Kind, &str)> = toks.iter().map(|t| (t.kind, t.text.as_str())).collect();
        assert_eq!(
            kinds,
            [
                (Kind::Literal, r##"r#"raw "quoted""#"##),
                (Kind::Literal, r#"br"b""#),
                (Kind::Literal, "b'x'"),
                (Kind::Literal, r"'\''"),
                (Kind::Literal, r"'\u{1F600}'"),
                (Kind::Literal, "'a'"),
                (Kind::Lifetime, "'life"),
                (Kind::Literal, "c\"c\""),
                (Kind::Literal, "1.5e-3"),
                (Kind::Literal, "0x1F"),
                (Kind::Ident, "r#type"),
                (Kind::Literal, "0"),
                (Kind::Punct, ".."),
                (Kind::Literal, "10"),
            ]
        );
    }

    #[test]
    fn line_numbers_follow_multiline_literals() {
        let toks = tokenize("a \"x\ny\" b\n/* \n */ c");
        let lines: Vec<usize> = toks.iter().map(|t| t.line).collect();
        assert_eq!(lines, [1, 1, 2, 4]);
    }

    #[test]
    fn trees_recover_from_bad_delimiters() {
        let t = lex("a ) ( b [ c } d");
        assert_eq!(t.len(), 2);
        assert!(t[0].is_ident("a"));
        let g = t[1].group_of(Delim::Paren).unwrap();
        assert!(g.trees[0].is_ident("b"));
        // the stray `}` was dropped, the bracket and paren groups closed at the end
        assert_eq!(join(&t), "a(b[c d])");
    }

    #[test]
    fn canonical_spacing_table() {
        let cases = [
            (
                "pub fn f < T : A + B > ( x : & 'a [ T ] , ) -> Vec < T > ;",
                "pub fn f<T: A + B>(x: &'a [T]) -> Vec<T>;",
            ),
            (
                "#[derive(Clone,Debug)]\npub struct S {\n    pub a: u32,\n    ..\n}",
                "#[derive(Clone, Debug)] pub struct S { pub a: u32, .. }",
            ),
            ("pub struct E {}", "pub struct E {}"),
            (
                "impl<T: Send + 'static> Pending<T> {}",
                "impl<T: Send + 'static> Pending<T> {}",
            ),
            (
                "pub fn f(&mut self, s: &'static str) -> Result<(), E>;",
                "pub fn f(&mut self, s: &'static str) -> Result<(), E>;",
            ),
            ("pub const ALL: [Kind; 7];", "pub const ALL: [Kind; 7];"),
            (
                "pub(crate) fn x(t: impl Fn(u32) -> u32 + Send);",
                "pub(crate) fn x(t: impl Fn(u32) -> u32 + Send);",
            ),
            ("id!(A, B,);", "id!(A, B);"),
            ("macro_rules! name {}", "macro_rules! name {}"),
            ("impl !Send for X {}", "impl !Send for X {}"),
            ("#![allow(x)]", "#![allow(x)]"),
            ("pub use a::{b, c::*};", "pub use a::{b, c::*};"),
            (
                "pub type A = <T as Tr>::Out;",
                "pub type A = <T as Tr>::Out;",
            ),
            (
                "fn f() -> ::std::io::Result<()>;",
                "fn f() -> ::std::io::Result<()>;",
            ),
            (
                "enum E { A = -1, B = 2 * 3 }",
                "enum E { A = -1, B = 2 * 3 }",
            ),
            (
                "fn f<T: ?Sized>(p: *const T) -> !;",
                "fn f<T: ?Sized>(p: *const T) -> !;",
            ),
            (
                "where F: for<'a> Fn(&'a str) -> Option<Box<dyn Error>>,",
                "where F: for<'a> Fn(&'a str) -> Option<Box<dyn Error>>,",
            ),
            (
                "pub fn new() -> Self { Self(Uuid::now_v7()) }",
                "pub fn new() -> Self { Self(Uuid::now_v7()) }",
            ),
            (
                "pub struct I<'a> { pub note: &'a str }",
                "pub struct I<'a> { pub note: &'a str }",
            ),
            ("vec![1, 2]; x.y()?.z", "vec![1, 2]; x.y()?.z"),
            ("impl Foo for [u8] {}", "impl Foo for [u8] {}"),
        ];
        for (src, want) in cases {
            assert_eq!(canon(src), want, "{src}");
        }
    }

    #[test]
    fn join_ignores_layout() {
        let a =
            "pub fn new(\n    title: impl Into<String>,\n    detail: impl Into<String>,\n) -> Self";
        let b = "pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Self";
        assert_eq!(canon(a), canon(b));
    }
}
