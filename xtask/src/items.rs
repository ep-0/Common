//! Item-level parsing over token trees: enough of Rust's item grammar to list a crate's public API and to skip test
//! code. Function bodies are never parsed; anything unrecognised is skipped one token tree at a time.

use crate::lex::{Delim, Group, Kind, Token, Tree, flatten};

/// An item's visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Vis {
    /// `pub`.
    Public,
    /// `pub(crate)`, `pub(super)`, `pub(in path)`.
    Restricted,
    /// No visibility keyword.
    Private,
}

/// What an [`Item`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemKind {
    Fn,
    Struct,
    Enum,
    Union,
    Trait,
    TypeAlias,
    Const,
    Static,
    Mod,
    Use,
    Impl,
    MacroRules,
    MacroCall,
    ExternCrate,
}

/// One outer attribute: the bracket group of `#[...]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Attr {
    pub(crate) group: Group,
}

/// Attribute paths (first segment) that are not part of an API signature: documentation, lint control, codegen hints,
/// instrumentation, thiserror's display messages and a module's `#[path]` (where its file is).
const DROPPED_ATTRS: &[&str] = &[
    "doc",
    "path",
    "allow",
    "expect",
    "warn",
    "deny",
    "forbid",
    "inline",
    "must_use",
    "track_caller",
    "cold",
    "rustfmt",
    "clippy",
    "instrument",
    "tracing",
    "diagnostic",
    "automatically_derived",
    "coverage",
    "error",
];

impl Attr {
    /// The attribute path (`derive`, `serde`, `tokio::test`).
    pub(crate) fn path(&self) -> String {
        let mut out = String::new();
        for tree in &self.group.trees {
            match tree {
                Tree::Token(t) if t.kind == Kind::Ident || t.is("::") => out.push_str(&t.text),
                _ => break,
            }
        }
        out
    }

    /// The arguments group (`(...)` after the path), if any.
    fn args(&self) -> Option<&Group> {
        self.group
            .trees
            .iter()
            .find_map(|t| t.group_of(Delim::Paren))
    }

    /// `#[test]`, `#[tokio::test]`, `#[bench]`, `#[cfg(test)]` or `#[cfg(all(test, ..))]`.
    pub(crate) fn is_test(&self) -> bool {
        let path = self.path();
        path == "test" || path.ends_with("::test") || path == "bench" || self.is_test_cfg()
    }

    /// `cfg(test)` or `cfg(all(test, ..))`: the form that makes a module test-only as an inner attribute.
    pub(crate) fn is_test_cfg(&self) -> bool {
        if self.path() != "cfg" {
            return false;
        }
        let Some(args) = self.args() else {
            return false;
        };
        match args.trees.as_slice() {
            [t] => t.is_ident("test"),
            [all, Tree::Group(inner)] if all.is_ident("all") => {
                inner.trees.iter().any(|t| t.is_ident("test"))
            }
            _ => false,
        }
    }

    /// True when the attribute is not part of a signature (see [`DROPPED_ATTRS`]); `cfg_attr(test, ..)` too.
    pub(crate) fn is_dropped(&self) -> bool {
        let path = self.path();
        let first = path.split("::").next().unwrap_or("");
        if DROPPED_ATTRS.contains(&first) {
            return true;
        }
        path == "cfg_attr"
            && self
                .args()
                .and_then(|a| a.trees.first())
                .is_some_and(|t| t.is_ident("test"))
    }

    /// `#` and the bracket group.
    pub(crate) fn to_trees(&self) -> Vec<Tree> {
        vec![
            Tree::Token(Token::punct("#")),
            Tree::Group(self.group.clone()),
        ]
    }
}

/// One parsed item.
#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) attrs: Vec<Attr>,
    pub(crate) vis: Vis,
    pub(crate) kind: ItemKind,
    /// Item name (`None` for `impl`, `use` and anonymous consts).
    pub(crate) name: Option<String>,
    /// From the first token after the visibility through the terminator (`;` or the body group).
    pub(crate) trees: Vec<Tree>,
}

impl Item {
    /// True if any attribute marks this as test-only code.
    pub(crate) fn is_test(&self) -> bool {
        self.attrs.iter().any(Attr::is_test)
    }

    /// The body group when the item ends with a brace group.
    pub(crate) fn body(&self) -> Option<&Group> {
        self.trees.last().and_then(|t| t.group_of(Delim::Brace))
    }

    /// The trees before the body group or the terminating `;`.
    pub(crate) fn head(&self) -> &[Tree] {
        match self.trees.last() {
            Some(t) if t.is(";") || t.group_of(Delim::Brace).is_some() => {
                &self.trees[..self.trees.len() - 1]
            }
            _ => &self.trees,
        }
    }

    /// For a macro invocation: its name (last path segment before `!`).
    pub(crate) fn macro_name(&self) -> Option<&str> {
        let bang = self.trees.iter().position(|t| t.is("!"))?;
        self.trees.get(bang.checked_sub(1)?)?.ident()
    }
}

/// The inner attributes (`#![..]`) at the start of a file or of a module or block body.
pub(crate) fn inner_attrs(trees: &[Tree]) -> Vec<Attr> {
    let mut out = Vec::new();
    let mut i = 0;
    while trees.get(i).is_some_and(|t| t.is("#")) && trees.get(i + 1).is_some_and(|t| t.is("!")) {
        let Some(g) = trees.get(i + 2).and_then(|t| t.group_of(Delim::Bracket)) else {
            break;
        };
        out.push(Attr { group: g.clone() });
        i += 3;
    }
    out
}

/// True when `trees` (a file, or a module or block body) starts with an inner `#![cfg(test)]`: all of it is test code.
pub(crate) fn is_test_only(trees: &[Tree]) -> bool {
    inner_attrs(trees).iter().any(Attr::is_test_cfg)
}

/// Leading outer attributes at `i` (inner attributes are skipped); returns them and the index after them.
pub(crate) fn take_attrs(trees: &[Tree], mut i: usize) -> (Vec<Attr>, usize) {
    let mut attrs = Vec::new();
    while i < trees.len() && trees[i].is("#") {
        if trees.get(i + 1).is_some_and(|t| t.is("!"))
            && trees
                .get(i + 2)
                .and_then(|t| t.group_of(Delim::Bracket))
                .is_some()
        {
            i += 3;
            continue;
        }
        match trees.get(i + 1).and_then(|t| t.group_of(Delim::Bracket)) {
            Some(g) => {
                attrs.push(Attr { group: g.clone() });
                i += 2;
            }
            None => break,
        }
    }
    (attrs, i)
}

/// The visibility at `i` and the index after it.
pub(crate) fn take_vis(trees: &[Tree], i: usize) -> (Vis, usize) {
    if !trees.get(i).is_some_and(|t| t.is_ident("pub")) {
        return (Vis::Private, i);
    }
    if trees
        .get(i + 1)
        .and_then(|t| t.group_of(Delim::Paren))
        .is_some()
    {
        (Vis::Restricted, i + 2)
    } else {
        (Vis::Public, i + 1)
    }
}

/// Parses the items of a module body (or a trait/impl body).
pub(crate) fn parse_items(trees: &[Tree]) -> Vec<Item> {
    let mut items = Vec::new();
    let mut i = 0;
    while i < trees.len() {
        let (attrs, after_attrs) = take_attrs(trees, i);
        if after_attrs >= trees.len() {
            break;
        }
        let (vis, start) = take_vis(trees, after_attrs);
        match classify(trees, start) {
            Some((kind, name, end)) => {
                items.push(Item {
                    attrs,
                    vis,
                    kind,
                    name,
                    trees: trees[start..end].to_vec(),
                });
                i = end;
            }
            None => i = start.max(i) + 1,
        }
    }
    items
}

fn ident_at(trees: &[Tree], i: usize) -> Option<&str> {
    trees.get(i).and_then(Tree::ident)
}

/// Index after the first `;` at or after `from` (or the end).
fn end_at_semicolon(trees: &[Tree], from: usize) -> usize {
    trees[from.min(trees.len())..]
        .iter()
        .position(|t| t.is(";"))
        .map_or(trees.len(), |p| from + p + 1)
}

/// Index after the first `;` or brace group at or after `from` (or the end).
fn end_at_body(trees: &[Tree], from: usize) -> usize {
    trees[from.min(trees.len())..]
        .iter()
        .position(|t| t.is(";") || t.group_of(Delim::Brace).is_some())
        .map_or(trees.len(), |p| from + p + 1)
}

/// Recognises the item starting at `start` (after attributes and visibility): its kind, name and end (exclusive).
/// `None` when the trees there do not start an item (a statement, an expression, an `extern` block).
pub(crate) fn classify(trees: &[Tree], start: usize) -> Option<(ItemKind, Option<String>, usize)> {
    let mut k = start;
    loop {
        match ident_at(trees, k) {
            Some("async" | "unsafe" | "safe" | "default" | "auto") => k += 1,
            Some("const")
                if matches!(
                    ident_at(trees, k + 1),
                    Some("fn" | "unsafe" | "async" | "extern")
                ) =>
            {
                k += 1
            }
            Some("extern") => {
                k += 1;
                if trees
                    .get(k)
                    .and_then(Tree::token)
                    .is_some_and(|t| t.kind == Kind::Literal)
                {
                    k += 1;
                }
                if ident_at(trees, k) == Some("crate") {
                    let name = ident_at(trees, k + 1).map(str::to_string);
                    return Some((ItemKind::ExternCrate, name, end_at_semicolon(trees, k)));
                }
                if trees
                    .get(k)
                    .and_then(|t| t.group_of(Delim::Brace))
                    .is_some()
                {
                    return None; // a foreign block
                }
            }
            _ => break,
        }
    }
    let name_after = |n: usize| ident_at(trees, n).map(str::to_string);
    let kw = ident_at(trees, k)?;
    let item = match kw {
        "fn" => (ItemKind::Fn, name_after(k + 1), end_at_body(trees, k)),
        "struct" => (ItemKind::Struct, name_after(k + 1), end_at_body(trees, k)),
        "union"
            if ident_at(trees, k + 1).is_some() && !trees.get(k + 2).is_some_and(|t| t.is("!")) =>
        {
            (ItemKind::Union, name_after(k + 1), end_at_body(trees, k))
        }
        "enum" => (ItemKind::Enum, name_after(k + 1), end_at_body(trees, k)),
        "trait" => (ItemKind::Trait, name_after(k + 1), end_at_body(trees, k)),
        "impl" => (ItemKind::Impl, None, end_at_body(trees, k)),
        "type" => (
            ItemKind::TypeAlias,
            name_after(k + 1),
            end_at_semicolon(trees, k),
        ),
        "const" => (
            ItemKind::Const,
            name_after(k + 1),
            end_at_semicolon(trees, k),
        ),
        "static" => {
            let n = if ident_at(trees, k + 1) == Some("mut") {
                k + 2
            } else {
                k + 1
            };
            (ItemKind::Static, name_after(n), end_at_semicolon(trees, k))
        }
        "mod" => (ItemKind::Mod, name_after(k + 1), end_at_body(trees, k)),
        "use" => (ItemKind::Use, None, end_at_semicolon(trees, k)),
        "macro_rules" if trees.get(k + 1).is_some_and(|t| t.is("!")) => {
            let group = k + 3;
            trees.get(group)?.group()?;
            let mut end = group + 1;
            if trees.get(end).is_some_and(|t| t.is(";")) {
                end += 1;
            }
            (ItemKind::MacroRules, name_after(k + 2), end)
        }
        _ => {
            // A macro invocation: `path::to::name! group [;]`.
            let mut j = k;
            while trees.get(j + 1).is_some_and(|t| t.is("::")) && ident_at(trees, j + 2).is_some() {
                j += 2;
            }
            if !trees.get(j + 1).is_some_and(|t| t.is("!")) {
                return None;
            }
            let group = trees.get(j + 2)?.group()?;
            let mut end = j + 3;
            if group.delim != Delim::Brace && trees.get(end).is_some_and(|t| t.is(";")) {
                end += 1;
            }
            (ItemKind::MacroCall, name_after(j), end)
        }
    };
    Some(item)
}

/// Keywords that start an expression statement ending in a block (no `;` needed after it).
const BLOCK_EXPR_KEYWORDS: &[&str] = &[
    "if", "match", "for", "while", "loop", "unsafe", "async", "const",
];

/// End (exclusive) of the element starting at `start` that an outer attribute applies to when it is not an item: a
/// struct field or enum variant (up to its `,`), a struct-literal field, a match arm (`pat => expr,` or
/// `pat => { .. }`), a statement (up to its `;`, or the end of its block for `if` / `match` / loops / blocks) or a
/// trailing expression (the end of the sequence).
fn element_end(trees: &[Tree], start: usize) -> usize {
    let n = trees.len();
    let block_like = trees
        .get(start)
        .is_some_and(|t| t.group_of(Delim::Brace).is_some())
        || ident_at(trees, start).is_some_and(|w| BLOCK_EXPR_KEYWORDS.contains(&w))
        || (trees
            .get(start)
            .and_then(Tree::token)
            .is_some_and(|t| t.kind == Kind::Lifetime)
            && trees.get(start + 1).is_some_and(|t| t.is(":")));
    // `<` / `>` are counted as generics (the commas of `HashMap<K, V>` do not end a field) until a top-level `=`.
    let mut depth = 0usize;
    let mut tracking = true;
    for k in start..n {
        let t = &trees[k];
        if t.is(";") {
            return k + 1;
        }
        if t.is("=>") {
            // A match arm: its body is a block (and an optional `,`) or an expression up to the next `,`.
            let body = k + 1;
            if trees
                .get(body)
                .and_then(|b| b.group_of(Delim::Brace))
                .is_some()
            {
                let end = body + 1;
                return if trees.get(end).is_some_and(|c| c.is(",")) {
                    end + 1
                } else {
                    end
                };
            }
            return trees[body.min(n)..]
                .iter()
                .position(|c| c.is(","))
                .map_or(n, |p| body + p + 1);
        }
        if t.is(",") && (depth == 0 || !tracking) {
            return k + 1;
        }
        if t.is("=") {
            tracking = false;
        } else if tracking && t.is("<") {
            depth += 1;
        } else if tracking && t.is(">") {
            depth = depth.saturating_sub(1);
        }
        if block_like
            && t.group_of(Delim::Brace).is_some()
            && !trees.get(k + 1).is_some_and(|e| e.is_ident("else"))
        {
            return k + 1;
        }
    }
    if depth > 0 {
        // An unbalanced `<` was a comparison (`x: a < b, ..`): the element ends at the first comma after all.
        if let Some(p) = trees[start.min(n)..].iter().position(|t| t.is(",")) {
            return start + p + 1;
        }
    }
    n
}

/// Removes test-only code at every depth: items, fields, variants, match arms and statements carrying a test
/// attribute (see [`Attr::is_test`]), and the contents of a module or block that starts with `#![cfg(test)]`.
pub(crate) fn strip_test_code(trees: &[Tree]) -> Vec<Tree> {
    if is_test_only(trees) {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(trees.len());
    let mut i = 0;
    while i < trees.len() {
        if trees[i].is("#") {
            let (attrs, after) = take_attrs(trees, i);
            if after > i && attrs.iter().any(Attr::is_test) {
                let (_, start) = take_vis(trees, after);
                i = match classify(trees, start) {
                    Some((_, _, end)) => end,
                    None => element_end(trees, start),
                };
                continue;
            }
        }
        out.push(match &trees[i] {
            Tree::Group(g) => Tree::Group(Group {
                delim: g.delim,
                line: g.line,
                trees: strip_test_code(&g.trees),
            }),
            t @ Tree::Token(_) => t.clone(),
        });
        i += 1;
    }
    out
}

/// Splits `trees` at top-level separators (`,`, and `;` when `semicolons`), tracking `<`/`>` depth so the commas of
/// generic arguments do not split. With `enum_like`, angle tracking stops after a top-level `=` (discriminant
/// expressions may contain `<<`). Each part keeps its trailing separator; empty parts are dropped.
pub(crate) fn split_top_level(trees: &[Tree], semicolons: bool, enum_like: bool) -> Vec<Vec<Tree>> {
    let mut parts = Vec::new();
    let mut cur: Vec<Tree> = Vec::new();
    let mut depth = 0usize;
    let mut tracking = true;
    for tree in trees {
        let tok = tree.token();
        let is_sep = tok.is_some_and(|t| t.is(",") || (semicolons && t.is(";")));
        if is_sep && (depth == 0 || !tracking) {
            cur.push(tree.clone());
            parts.push(std::mem::take(&mut cur));
            depth = 0;
            tracking = true;
            continue;
        }
        if let Some(t) = tok {
            if t.is("=") && enum_like && depth == 0 {
                tracking = false;
            } else if tracking && t.is("<") {
                depth += 1;
            } else if tracking && t.is(">") {
                depth = depth.saturating_sub(1);
            }
        }
        cur.push(tree.clone());
    }
    if !cur.is_empty() {
        parts.push(cur);
    }
    parts.retain(|p| p.iter().any(|t| !t.is(",") && !t.is(";")));
    parts
}

/// The index in `trees` of the base name of a type path (`&'a mut foo::Bar<T>` -> the index of `Bar`); `None` for
/// tuples, slices and arrays.
pub(crate) fn type_base_index(trees: &[Tree]) -> Option<usize> {
    let mut i = 0;
    while let Some(t) = trees.get(i).and_then(Tree::token) {
        let skip = t.is("&")
            || t.is("*")
            || t.is("!")
            || t.kind == Kind::Lifetime
            || (t.kind == Kind::Ident && matches!(t.text.as_str(), "mut" | "dyn" | "const"));
        if !skip {
            break;
        }
        i += 1;
    }
    if trees.get(i).is_some_and(|t| t.is("::")) {
        i += 1;
    }
    // `seg :: seg :: .. :: Base`, ending before anything that is not `::` (generics, `for`, `where`).
    let mut base = None;
    while trees.get(i).and_then(Tree::ident).is_some() {
        base = Some(i);
        if !trees.get(i + 1).is_some_and(|t| t.is("::")) {
            break;
        }
        i += 2;
    }
    base
}

/// The base name of a type path (`&'a mut foo::Bar<T>` -> `Bar`); `None` for tuples, slices and arrays.
pub(crate) fn type_base_name(trees: &[Tree]) -> Option<String> {
    type_base_index(trees)
        .and_then(|i| trees[i].ident())
        .map(str::to_string)
}

/// An `impl` header split into its trait (for trait impls) and self type. `head` is [`Item::head`] of an impl.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImplHeader {
    /// Trait path trees (`fmt::Display`, `From<Uuid>`); `None` for an inherent impl.
    pub(crate) trait_path: Option<Vec<Tree>>,
    /// Self type trees, without the where clause.
    pub(crate) self_ty: Vec<Tree>,
    /// Index in the parsed head where the trait path starts (trait impls only; 0 otherwise).
    pub(crate) trait_at: usize,
    /// Index in the parsed head where the self type starts.
    pub(crate) self_at: usize,
}

impl ImplHeader {
    pub(crate) fn parse(head: &[Tree]) -> Self {
        let Some(at) = head.iter().position(|t| t.is_ident("impl")) else {
            return Self::default();
        };
        let mut j = at + 1;
        if head.get(j).is_some_and(|t| t.is("<")) {
            let mut depth = 0usize;
            while j < head.len() {
                if head[j].is("<") {
                    depth += 1;
                } else if head[j].is(">") {
                    depth -= 1;
                    if depth == 0 {
                        j += 1;
                        break;
                    }
                }
                j += 1;
            }
        }
        let mut rest: Vec<Tree> = Vec::new();
        let mut depth = 0usize;
        let mut for_at = None;
        for (n, tree) in head[j.min(head.len())..].iter().enumerate() {
            if tree.is("<") {
                depth += 1;
            } else if tree.is(">") {
                depth = depth.saturating_sub(1);
            } else if depth == 0 && tree.is_ident("where") {
                break;
            } else if depth == 0
                && tree.is_ident("for")
                && for_at.is_none()
                && !head.get(j + n + 1).is_some_and(|t| t.is("<"))
            {
                for_at = Some(rest.len());
            }
            rest.push(tree.clone());
        }
        match for_at {
            Some(f) => Self {
                trait_path: Some(rest[..f].to_vec()),
                self_ty: rest[f + 1..].to_vec(),
                trait_at: j,
                self_at: j + f + 1,
            },
            None => Self {
                trait_path: None,
                self_ty: rest,
                trait_at: 0,
                self_at: j,
            },
        }
    }
}

/// True when any token in `trees` (at any depth) is the identifier `name`.
pub(crate) fn mentions(trees: &[Tree], name: &str) -> bool {
    flatten(trees).iter().any(|t| t.is_ident(name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lex::{join, lex};

    fn items(src: &str) -> Vec<Item> {
        parse_items(&lex(src))
    }

    #[test]
    fn classifies_items() {
        let src = r#"
            #![allow(dead_code)]
            use std::fmt;
            pub(crate) mod a;
            pub mod b { pub fn x() {} }
            /// doc
            #[derive(Clone)]
            pub struct S<T: Fn(u32)>(pub T, u8) where T: Clone;
            pub struct U;
            pub union N { a: u32 }
            pub enum E { A = 1 << 2, B }
            pub trait T: Send { fn f(&self) -> u32 { 1 } }
            impl<T> fmt::Display for S<T> { fn fmt(&self) {} }
            pub type A = u32;
            pub const C: [u8; 2] = [1, 2];
            pub static mut M: u32 = 0;
            pub const unsafe fn cf() {}
            pub async fn af() -> u32 { 0 }
            extern crate alloc;
            extern "C" { fn ext(); }
            macro_rules! m { () => {} }
            id!(X, Y);
            foo::bar! { z }
            let stray = 1;
        "#;
        let got: Vec<(ItemKind, Option<String>, Vis)> = items(src)
            .into_iter()
            .map(|i| (i.kind, i.name, i.vis))
            .collect();
        let s = |x: &str| Some(x.to_string());
        assert_eq!(
            got,
            [
                (ItemKind::Use, None, Vis::Private),
                (ItemKind::Mod, s("a"), Vis::Restricted),
                (ItemKind::Mod, s("b"), Vis::Public),
                (ItemKind::Struct, s("S"), Vis::Public),
                (ItemKind::Struct, s("U"), Vis::Public),
                (ItemKind::Union, s("N"), Vis::Public),
                (ItemKind::Enum, s("E"), Vis::Public),
                (ItemKind::Trait, s("T"), Vis::Public),
                (ItemKind::Impl, None, Vis::Private),
                (ItemKind::TypeAlias, s("A"), Vis::Public),
                (ItemKind::Const, s("C"), Vis::Public),
                (ItemKind::Static, s("M"), Vis::Public),
                (ItemKind::Fn, s("cf"), Vis::Public),
                (ItemKind::Fn, s("af"), Vis::Public),
                (ItemKind::ExternCrate, s("alloc"), Vis::Private),
                (ItemKind::MacroRules, s("m"), Vis::Private),
                (ItemKind::MacroCall, s("id"), Vis::Private),
                (ItemKind::MacroCall, s("bar"), Vis::Private),
            ]
        );
    }

    #[test]
    fn attributes_and_test_detection() {
        let it = items(
            "#[cfg(test)] mod tests {} #[cfg(any(test, feature = \"x\"))] mod fake; #[tokio::test] async fn t() {}",
        );
        assert!(it[0].is_test());
        assert!(!it[1].is_test());
        assert!(it[2].is_test());
        let all = items("#[cfg(all(test, windows))] fn w() {}");
        assert!(all[0].is_test());
        let d = items(
            "#[doc = \"x\"] #[allow(x)] #[must_use] #[serde(default)] #[cfg_attr(test, derive(Debug))] fn f() {}",
        );
        let dropped: Vec<bool> = d[0].attrs.iter().map(Attr::is_dropped).collect();
        assert_eq!(dropped, [true, true, true, false, true]);
    }

    #[test]
    fn strips_test_code_at_every_depth() {
        let src = "fn a() {} #[cfg(test)] mod tests { fn b() {} } impl X { #[test] fn c() {} fn d() {} } \
                   fn e() { #[cfg(test)] let x = 1; f(); }";
        let out = join(&strip_test_code(&lex(src)));
        assert_eq!(out, "fn a() {} impl X { fn d() {} } fn e() { f(); }");
    }

    #[test]
    fn strips_test_fields_variants_arms_and_statements_only() {
        let cases = [
            // Struct fields: only the attributed one goes, generics included.
            (
                "struct S { #[cfg(test)] pub calls: HashMap<K, V>, pub ollama: OllamaClient }",
                "struct S { pub ollama: OllamaClient }",
            ),
            (
                "struct S { a: u8, #[cfg(test)] calls: Vec<String> }",
                "struct S { a: u8 }",
            ),
            // Enum variants, tuple and struct-like.
            (
                "enum E { #[cfg(test)] Probe { x: u8 }, Quit, #[cfg(test)] T(u8), Last }",
                "enum E { Quit, Last }",
            ),
            // Match arms: an expression arm, a block arm without a comma, a guarded arm.
            (
                "match c { #[cfg(test)] Cmd::Probe => probe(), Cmd::Quit => c.unload(m, t).await, }",
                "match c { Cmd::Quit => c.unload(m, t).await }",
            ),
            (
                "match c { #[cfg(test)] Cmd::P { x } => { p(x) } Cmd::Q => q() }",
                "match c { Cmd::Q => q() }",
            ),
            (
                "match c { #[cfg(test)] x if a < b => 1, y => 2 }",
                "match c { y => 2 }",
            ),
            // Struct-literal fields, including a comparison that is not a generic.
            (
                "S { #[cfg(test)] calls: Vec::new(), ollama }",
                "S { ollama }",
            ),
            ("S { #[cfg(test)] x: a < b, y: c }", "S { y: c }"),
            // Statements: `let`, an expression statement, `if`/`else` blocks, a bare block, a trailing expression.
            (
                "fn f() { #[cfg(test)] let x = S { a: 1 }; g(); }",
                "fn f() { g(); }",
            ),
            (
                "fn f() { #[cfg(test)] if a { b() } else { c() } g(); }",
                "fn f() { g(); }",
            ),
            ("fn f() { #[cfg(test)] { b() } g() }", "fn f() { g() }"),
            ("fn f() { g(); #[cfg(test)] h() }", "fn f() { g(); }"),
            // Inner `#![cfg(test)]`: the whole module body or file.
            (
                "mod t { #![cfg(test)] fn x() { c.unload(m, t); } } fn y() {}",
                "mod t {} fn y() {}",
            ),
            ("#![cfg(test)]\nfn x() {}", ""),
            ("#![allow(x)]\nfn x() {}", "#![allow(x)] fn x() {}"),
        ];
        for (src, want) in cases {
            assert_eq!(join(&strip_test_code(&lex(src))), want, "{src}");
        }
        assert!(is_test_only(&lex(
            "#![allow(x)] #![cfg(all(test, windows))] fn f() {}"
        )));
        assert!(!is_test_only(&lex("#![cfg(feature = \"fake\")] fn f() {}")));
    }

    #[test]
    fn split_respects_generics_and_discriminants() {
        let t = lex("pub a: HashMap<K, V>, b: u32, ..");
        let parts: Vec<String> = split_top_level(&t, false, false)
            .iter()
            .map(|p| join(p))
            .collect();
        assert_eq!(parts, ["pub a: HashMap<K, V>,", "b: u32,", ".."]);
        let e = lex("A = 1 << 2, B(Vec<(u8, u8)>), C { x: u8, y: u8 },");
        let parts: Vec<String> = split_top_level(&e, false, true)
            .iter()
            .map(|p| join(p))
            .collect();
        assert_eq!(
            parts,
            ["A = 1 << 2,", "B(Vec<(u8, u8)>),", "C { x: u8, y: u8 },"]
        );
    }

    #[test]
    fn impl_headers() {
        let h = |src: &str| {
            let it = items(src);
            let hdr = ImplHeader::parse(it[0].head());
            (
                hdr.trait_path.map(|t| join(&t)),
                join(&hdr.self_ty),
                type_base_name(&hdr.self_ty),
            )
        };
        assert_eq!(
            h("impl<T> From<T> for Foo<T> where T: X {}"),
            (Some("From<T>".into()), "Foo<T>".into(), Some("Foo".into()))
        );
        assert_eq!(
            h("impl fmt::Display for crate::a::Violation {}"),
            (
                Some("fmt::Display".into()),
                "crate::a::Violation".into(),
                Some("Violation".into())
            )
        );
        assert_eq!(
            h("unsafe impl Send for Bar {}"),
            (Some("Send".into()), "Bar".into(), Some("Bar".into()))
        );
        assert_eq!(
            h("impl<F> Sink for F where F: for<'a> Fn(&'a str) {}"),
            (Some("Sink".into()), "F".into(), Some("F".into()))
        );
        assert_eq!(
            h("impl<'a> Input<'a> {}"),
            (None, "Input<'a>".into(), Some("Input".into()))
        );
        assert_eq!(h("impl Tr for &'a mut [u8] {}").2, None);
        let it = items("impl<T> fmt::Display for crate::a::Foo<T> {}");
        let head = it[0].head();
        let hdr = ImplHeader::parse(head);
        assert_eq!(join(&head[hdr.trait_at..hdr.trait_at + 3]), "fmt::Display");
        assert_eq!(join(&head[hdr.self_at..]), "crate::a::Foo<T>");
        assert_eq!(
            type_base_index(&hdr.self_ty).map(|i| join(&hdr.self_ty[i..=i])),
            Some("Foo".to_string())
        );
    }
}
