//! Public API listings for `check-contracts` and `contracts --write`.
//!
//! # Item strings
//!
//! A listing is a sorted set of item strings. Each is one public item in canonical single-line form
//! ([`crate::lex::join_tokens`]), prefixed with `[module::path] ` unless it is at the crate root:
//!
//! - `fn`: the signature with the body replaced by `;`.
//! - `struct` / `union` / `enum`: one string with every public field (a private named field collapses into a final
//!   `..`, a private tuple field becomes `_`; braces without a public field read `{ .. }`) or every variant, in
//!   declaration order.
//! - `const` / `static`: name and type only (values are not contracts); `type` aliases in full.
//! - `trait`: a header string `pub trait T: Bounds {}` plus one string per trait item, `pub trait T: Bounds { fn f(); }`.
//! - inherent `impl`: one string per `pub` member, `impl<T> S<T> { pub fn f(); }`; trait impls: a header string
//!   `impl Display for S {}` plus their associated types and consts.
//! - `pub mod m;`, flattened `pub use` lines, `#[macro_export] macro_rules! m {}` and item-level macro invocations.
//!
//! Doc comments and non-signature attributes (lints, `inline`, `must_use`, thiserror messages, ...) are dropped;
//! `derive`, `serde`, `cfg`, `repr`, `non_exhaustive` and the like are kept.
//!
//! # Code
//!
//! Extraction starts at `lib.rs` and follows `mod` declarations (`#[cfg(test)]` code, `#![cfg(test)]` modules and
//! `#[cfg(test)]` fields and variants are skipped; a module's inner `#![cfg(..)]` is listed on its `mod` line). Items
//! of public modules are listed where they are; an item of a private module is listed where a `pub use` re-exports it,
//! under the name it is exported as (`pub use imp::Settings as AppSettings` lists `pub struct AppSettings` and its
//! impls; that `pub use` line is then omitted). `impl` blocks are listed with their self type when it is an exported
//! local type, or with their trait when the self type is not a local type (`impl Source for Arc<T>`); impls of
//! private local types and of crate-private traits are not API. `pub use` lines that point outside the crate or into
//! public modules are kept as they are.
//!
//! # Listings
//!
//! The rendered form is Rust-like text: modules nest as `pub mod m { .. }`, the members of one trait or impl are
//! grouped under a single header, and long structs and enums are broken one field per line. Parsing it back with
//! [`listing_items`] gives exactly the same item strings, whatever the layout.
//!
//! # Comparing
//!
//! `check-contracts` matches items by [`comparison_key`] and then [`paths_compatible`], not by the strings themselves:
//! how a signature spells a type path depends on the file's imports (`fmt::Display` or `Display`), and a by-value
//! parameter's `mut` binding is not part of the API, so neither makes a difference. A differing qualifier does
//! (`io::Result` against `anyhow::Result`): only a spelling that is a suffix of the other is the same path.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};

use crate::items::{
    Attr, ImplHeader, Item, ItemKind, Vis, inner_attrs, parse_items, split_top_level, take_attrs,
    take_vis, type_base_index, type_base_name,
};
use crate::lex::{Delim, Group, Kind, Token, Tree, flatten, is_keyword, join, join_tokens, lex};

/// Item-level macros whose invocations are not API (unless they mention `pub`).
const IGNORED_MACROS: &[&str] = &[
    "thread_local",
    "compile_error",
    "include",
    "const_assert",
    "const_assert_eq",
    "assert_impl_all",
    "assert_not_impl_any",
];

/// Rendered lines longer than this break structs, enums, traits and impls into one member per line.
const WIDTH: usize = 100;

fn punct(text: &str) -> Tree {
    Tree::Token(Token::punct(text))
}

fn ident(text: &str) -> Tree {
    Tree::Token(Token::new(Kind::Ident, text, 0))
}

fn brace(trees: Vec<Tree>) -> Tree {
    Tree::Group(Group {
        delim: Delim::Brace,
        line: 0,
        trees,
    })
}

/// Removes non-signature attributes ([`Attr::is_dropped`]) and inner attributes at every depth.
fn clean(trees: &[Tree]) -> Vec<Tree> {
    let mut out = Vec::with_capacity(trees.len());
    let mut i = 0;
    while i < trees.len() {
        if trees[i].is("#") {
            if trees.get(i + 1).is_some_and(|t| t.is("!"))
                && trees
                    .get(i + 2)
                    .and_then(|t| t.group_of(Delim::Bracket))
                    .is_some()
            {
                i += 3;
                continue;
            }
            if let Some(g) = trees.get(i + 1).and_then(|t| t.group_of(Delim::Bracket)) {
                if !(Attr { group: g.clone() }).is_dropped() {
                    out.push(trees[i].clone());
                    out.push(trees[i + 1].clone());
                }
                i += 2;
                continue;
            }
        }
        out.push(match &trees[i] {
            Tree::Group(g) => Tree::Group(Group {
                delim: g.delim,
                line: g.line,
                trees: clean(&g.trees),
            }),
            t @ Tree::Token(_) => t.clone(),
        });
        i += 1;
    }
    out
}

/// Canonical text of `trees` without non-signature attributes.
fn text(trees: &[Tree]) -> String {
    join(&clean(trees))
}

fn outer(attrs: &[Attr]) -> Vec<Tree> {
    attrs.iter().flat_map(Attr::to_trees).collect()
}

fn strip_trailing_comma(part: &[Tree]) -> &[Tree] {
    match part.last() {
        Some(t) if t.is(",") => &part[..part.len() - 1],
        _ => part,
    }
}

/// `trees` up to the first `=` outside generics, then `;` (`const X: T = v;` -> `const X: T;`).
fn without_value(trees: &[Tree]) -> Vec<Tree> {
    let mut depth = 0usize;
    for (i, t) in trees.iter().enumerate() {
        if t.is("<") {
            depth += 1;
        } else if t.is(">") {
            depth = depth.saturating_sub(1);
        } else if depth == 0 && t.is("=") {
            let mut out = trees[..i].to_vec();
            out.push(punct(";"));
            return out;
        }
    }
    trees.to_vec()
}

/// A function signature: the head and `;`.
fn fn_sig(item: &Item) -> Vec<Tree> {
    let mut out = item.head().to_vec();
    out.push(punct(";"));
    out
}

fn named_fields(trees: &[Tree]) -> Vec<Tree> {
    let mut out = Vec::new();
    let mut private = false;
    for part in split_top_level(trees, false, false) {
        let part = strip_trailing_comma(&part);
        if part.len() == 1 && part[0].is("..") {
            private = true;
            continue;
        }
        let (attrs, after_attrs) = take_attrs(part, 0);
        if attrs.iter().any(Attr::is_test) {
            continue; // a `#[cfg(test)]` field is not in the non-test API
        }
        let (vis, _) = take_vis(part, after_attrs);
        if vis == Vis::Public {
            out.extend_from_slice(part);
            out.push(punct(","));
        } else {
            private = true;
        }
    }
    // A braced struct without public fields reads `{ .. }` (also for `{}`: hand-written listings use
    // `{ /* private */ }`, and an empty braced struct is constructible either way only inside its crate's view).
    if private || out.is_empty() {
        out.push(punct(".."));
    }
    out
}

fn tuple_fields(trees: &[Tree]) -> Vec<Tree> {
    let mut out = Vec::new();
    for part in split_top_level(trees, false, false) {
        let part = strip_trailing_comma(&part);
        let (attrs, after_attrs) = take_attrs(part, 0);
        if attrs.iter().any(Attr::is_test) {
            continue;
        }
        let (vis, _) = take_vis(part, after_attrs);
        if vis == Vis::Public {
            out.extend_from_slice(part);
        } else {
            out.push(ident("_"));
        }
        out.push(punct(","));
    }
    out
}

fn struct_sig(item: &Item) -> Vec<Tree> {
    let head = item.head();
    if let Some(body) = item.body() {
        let mut out = head.to_vec();
        out.push(brace(named_fields(&body.trees)));
        return out;
    }
    // Tuple or unit struct: the field group is the first paren group outside the generics.
    let mut depth = 0usize;
    let mut out = Vec::with_capacity(head.len() + 1);
    let mut done = false;
    for t in head {
        if t.is("<") {
            depth += 1;
        } else if t.is(">") {
            depth = depth.saturating_sub(1);
        }
        match t.group_of(Delim::Paren) {
            Some(g) if depth == 0 && !done => {
                out.push(Tree::Group(Group {
                    delim: Delim::Paren,
                    line: g.line,
                    trees: tuple_fields(&g.trees),
                }));
                done = true;
            }
            _ => out.push(t.clone()),
        }
    }
    out.push(punct(";"));
    out
}

fn enum_sig(item: &Item) -> Vec<Tree> {
    let mut out = item.head().to_vec();
    let variants = item
        .body()
        .map(|b| {
            split_top_level(&b.trees, false, true)
                .into_iter()
                .filter(|v| !take_attrs(v, 0).0.iter().any(Attr::is_test))
                .collect::<Vec<_>>()
                .concat()
        })
        .unwrap_or_default();
    out.push(brace(variants));
    out
}

fn is_macro_export(item: &Item) -> bool {
    item.attrs.iter().any(|a| a.path() == "macro_export")
}

fn macro_call_is_api(item: &Item) -> bool {
    let ignored = item
        .macro_name()
        .is_some_and(|n| IGNORED_MACROS.contains(&n));
    !ignored || crate::items::mentions(&item.trees, "pub")
}

/// The signature of a trait or impl member, `None` for members that are not listed.
fn member_sig(m: &Item) -> Option<Vec<Tree>> {
    match m.kind {
        ItemKind::Fn => Some(fn_sig(m)),
        ItemKind::Const | ItemKind::Static => Some(without_value(&m.trees)),
        ItemKind::TypeAlias | ItemKind::MacroCall => Some(m.trees.clone()),
        _ => None,
    }
}

fn members(item: &Item) -> Vec<Item> {
    item.body()
        .map(|b| parse_items(&b.trees))
        .unwrap_or_default()
        .into_iter()
        .filter(|m| !m.is_test())
        .collect()
}

/// The listing strings of an `impl` block (see the module docs).
fn impl_api(item: &Item) -> Vec<String> {
    let mut header = outer(&item.attrs);
    header.extend_from_slice(item.head());
    let with_member = |member: Vec<Tree>| {
        let mut t = header.clone();
        t.push(brace(member));
        text(&t)
    };
    let is_trait_impl = ImplHeader::parse(item.head()).trait_path.is_some();
    let mut out = Vec::new();
    if is_trait_impl {
        out.push(with_member(Vec::new()));
    }
    for m in members(item) {
        let listed = if is_trait_impl {
            matches!(m.kind, ItemKind::TypeAlias | ItemKind::Const)
        } else {
            m.vis == Vis::Public
        };
        if !listed {
            continue;
        }
        if let Some(sig) = member_sig(&m) {
            let mut member = outer(&m.attrs);
            if m.vis == Vis::Public {
                member.push(ident("pub"));
            }
            member.extend(sig);
            out.push(with_member(member));
        }
    }
    out
}

/// The listing strings of a non-`impl`, non-`use` item, with `extra` attributes in front (a re-export's `cfg`).
fn item_api(item: &Item, extra: &[Attr]) -> Vec<String> {
    let mut prefix = outer(extra);
    prefix.extend(outer(&item.attrs));
    if item.vis == Vis::Public {
        prefix.push(ident("pub"));
    }
    let with = |body: Vec<Tree>| {
        let mut t = prefix.clone();
        t.extend(body);
        text(&t)
    };
    match item.kind {
        ItemKind::Fn => vec![with(fn_sig(item))],
        ItemKind::Struct | ItemKind::Union => vec![with(struct_sig(item))],
        ItemKind::Enum => vec![with(enum_sig(item))],
        ItemKind::Const | ItemKind::Static => vec![with(without_value(&item.trees))],
        ItemKind::TypeAlias | ItemKind::ExternCrate | ItemKind::MacroCall => {
            vec![with(item.trees.clone())]
        }
        ItemKind::Mod => {
            let mut head = item.head().to_vec();
            head.push(punct(";"));
            vec![with(head)]
        }
        ItemKind::MacroRules if is_macro_export(item) => {
            let name = item.name.as_deref().unwrap_or("_");
            vec![with(vec![
                ident("macro_rules"),
                punct("!"),
                ident(name),
                brace(Vec::new()),
            ])]
        }
        ItemKind::Trait => {
            let mut header = prefix.clone();
            header.extend_from_slice(item.head());
            let with_member = |member: Vec<Tree>| {
                let mut t = header.clone();
                t.push(brace(member));
                text(&t)
            };
            let mut out = vec![with_member(Vec::new())];
            for m in members(item) {
                if let Some(sig) = member_sig(&m) {
                    let mut member = outer(&m.attrs);
                    member.extend(sig);
                    out.push(with_member(member));
                }
            }
            out
        }
        ItemKind::MacroRules | ItemKind::Use | ItemKind::Impl => Vec::new(),
    }
}

/// The flattened paths of a `use` item (`use a::{b, c::*};` -> `a::b`, `a::c::*`).
fn use_paths(item: &Item) -> Vec<String> {
    let inner = item.trees.get(1..).unwrap_or(&[]);
    let inner = match inner.last() {
        Some(t) if t.is(";") => &inner[..inner.len() - 1],
        _ => inner,
    };
    let mut out = Vec::new();
    flatten_use(inner, "", &mut out);
    out
}

fn flatten_use(trees: &[Tree], prefix: &str, out: &mut Vec<String>) {
    for part in split_top_level(trees, false, false) {
        let part = strip_trailing_comma(&part);
        match part.last().and_then(|t| t.group_of(Delim::Brace)) {
            Some(g) => {
                let pre = format!("{prefix}{}", join(&part[..part.len() - 1]));
                flatten_use(&g.trees, &pre, out);
            }
            None => {
                let full = format!("{prefix}{}", join(part));
                let full = full.replace("::self as ", " as ");
                let full = full
                    .strip_suffix("::self")
                    .map_or(full.clone(), str::to_string);
                out.push(full);
            }
        }
    }
}

fn use_line(attrs: &[Attr], path: &str) -> String {
    let mut t = outer(attrs);
    t.push(ident("pub"));
    t.push(ident("use"));
    t.extend(lex(path));
    t.push(punct(";"));
    text(&t)
}

fn is_type_kind(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Struct | ItemKind::Enum | ItemKind::Union | ItemKind::TypeAlias
    )
}

/// `item` with its name changed to `name` (a renaming re-export lists the item under the exported name).
fn renamed(item: &Item, name: &str) -> Item {
    let mut out = item.clone();
    if let Some(old) = item.name.as_deref()
        && let Some(Tree::Token(t)) = out.trees.iter_mut().find(|t| t.is_ident(old))
    {
        t.text = name.to_string();
    }
    out.name = Some(name.to_string());
    out
}

/// The `impl` block `item` with the base name of the path starting at head index `at` (its self type, or its trait)
/// changed to `name`.
fn renamed_impl(item: &Item, at: usize, name: &str) -> Item {
    let mut out = item.clone();
    let head_len = item.head().len();
    if let Some(i) = item
        .trees
        .get(at..head_len)
        .and_then(type_base_index)
        .map(|i| at + i)
        && let Some(Tree::Token(t)) = out.trees.get_mut(i)
    {
        t.text = name.to_string();
    }
    out
}

fn prefixed(path: &[String], item: &str) -> String {
    if path.is_empty() {
        item.to_string()
    } else {
        format!("[{}] {item}", path.join("::"))
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Code: a crate's module tree.

struct Module {
    path: Vec<String>,
    /// The module and all its ancestors are `pub`.
    public: bool,
    parent: Option<usize>,
    items: Vec<Item>,
    children: BTreeMap<String, usize>,
}

/// A crate's non-test module tree, loaded from `lib.rs`.
pub(crate) struct CrateSource {
    modules: Vec<Module>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ItemRef {
    module: usize,
    item: usize,
}

/// Where an item is listed: the module path, and the name it is re-exported as (`None` = its own name).
type ListedAt = (Vec<String>, Option<String>);

/// An exported item: the item, the module path it is listed under, extra attributes (of its `pub use`), and the name
/// it is re-exported as.
type Export = (ItemRef, Vec<String>, Vec<Attr>, Option<String>);

impl CrateSource {
    /// Loads the crate whose root is `lib_rs`, following every non-test `mod` declaration.
    ///
    /// # Errors
    ///
    /// A source file cannot be read, or a declared module has no file.
    pub(crate) fn load(lib_rs: &Path) -> anyhow::Result<Self> {
        let src = std::fs::read_to_string(lib_rs)
            .with_context(|| format!("reading {}", lib_rs.display()))?;
        let dir = lib_rs.parent().unwrap_or(Path::new(".")).to_path_buf();
        let mut krate = Self {
            modules: Vec::new(),
        };
        krate.load_module(&lex(&src), Vec::new(), true, None, &dir, &dir)?;
        Ok(krate)
    }

    /// Loads a module from its trees. `children_dir` is where its child module files live, `path_base` what a
    /// `#[path]` on its `mod` declarations is relative to (see [`module_file`]).
    ///
    /// A child module whose file or body starts with `#![cfg(test)]` is skipped like `#[cfg(test)] mod`; another
    /// inner `#![cfg(..)]` is listed on the child's `mod` declaration, as if it were written there.
    fn load_module(
        &mut self,
        trees: &[Tree],
        path: Vec<String>,
        public: bool,
        parent: Option<usize>,
        children_dir: &Path,
        path_base: &Path,
    ) -> anyhow::Result<usize> {
        let mut items: Vec<Item> = parse_items(trees)
            .into_iter()
            .filter(|i| !i.is_test())
            .collect();
        let idx = self.modules.len();
        self.modules.push(Module {
            path: path.clone(),
            public,
            parent,
            items: Vec::new(),
            children: BTreeMap::new(),
        });
        let mut test_only = Vec::new();
        for (n, item) in items.iter_mut().enumerate() {
            if item.kind != ItemKind::Mod {
                continue;
            }
            let Some(name) = item.name.clone() else {
                continue;
            };
            let (child_trees, dir, base) = match item.body() {
                Some(body) => {
                    let dir = children_dir.join(&name);
                    (body.trees.clone(), dir.clone(), dir)
                }
                None => {
                    let (file, dir) = module_file(children_dir, path_base, &name, item)?;
                    let src = std::fs::read_to_string(&file)
                        .with_context(|| format!("reading {}", file.display()))?;
                    let base = file.parent().unwrap_or(&dir).to_path_buf();
                    (lex(&src), dir, base)
                }
            };
            let inner = inner_attrs(&child_trees);
            if inner.iter().any(Attr::is_test_cfg) {
                test_only.push(n);
                continue;
            }
            item.attrs
                .extend(inner.into_iter().filter(|a| a.path() == "cfg"));
            let child_public = public && item.vis == Vis::Public;
            let mut child_path = path.clone();
            child_path.push(name.clone());
            let child = self.load_module(
                &child_trees,
                child_path,
                child_public,
                Some(idx),
                &dir,
                &base,
            )?;
            self.modules[idx].children.insert(name, child);
        }
        for n in test_only.into_iter().rev() {
            items.remove(n);
        }
        self.modules[idx].items = items;
        Ok(idx)
    }

    fn item(&self, r: ItemRef) -> &Item {
        &self.modules[r.module].items[r.item]
    }

    /// Every listing string of the crate's public API.
    pub(crate) fn api(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut exported: Vec<Export> = Vec::new();
        for (mi, m) in self.modules.iter().enumerate() {
            for (ii, item) in m.items.iter().enumerate() {
                let here = ItemRef {
                    module: mi,
                    item: ii,
                };
                if item.kind == ItemKind::MacroRules {
                    if is_macro_export(item) {
                        exported.push((here, Vec::new(), Vec::new(), None));
                    }
                    continue;
                }
                if !m.public || item.kind == ItemKind::Impl {
                    continue;
                }
                match item.kind {
                    ItemKind::MacroCall => {
                        if macro_call_is_api(item) {
                            exported.push((here, m.path.clone(), Vec::new(), None));
                        }
                    }
                    ItemKind::Use if item.vis == Vis::Public => {
                        for path in use_paths(item) {
                            let (targets, lines) = self.resolve(mi, &path, 0);
                            for (t, alias) in targets {
                                exported.push((t, m.path.clone(), item.attrs.clone(), alias));
                            }
                            for line in lines {
                                out.insert(prefixed(&m.path, &use_line(&item.attrs, &line)));
                            }
                        }
                    }
                    _ if item.vis == Vis::Public => {
                        exported.push((here, m.path.clone(), Vec::new(), None))
                    }
                    _ => {}
                }
            }
        }
        // Item -> where it is listed: (module path, the name it is re-exported as).
        let mut paths: BTreeMap<ItemRef, BTreeSet<ListedAt>> = BTreeMap::new();
        for (target, path, extra, alias) in exported {
            let item = self.item(target);
            let strings = match &alias {
                Some(a) => item_api(&renamed(item, a), &extra),
                None => item_api(item, &extra),
            };
            for s in strings {
                out.insert(prefixed(&path, &s));
            }
            paths.entry(target).or_default().insert((path, alias));
        }
        for (mi, m) in self.modules.iter().enumerate() {
            for item in m.items.iter().filter(|i| i.kind == ItemKind::Impl) {
                let header = ImplHeader::parse(item.head());
                let trait_ref = header
                    .trait_path
                    .as_deref()
                    .and_then(type_base_name)
                    .and_then(|n| self.find_type(mi, &n, true));
                if trait_ref.is_some_and(|r| !paths.contains_key(&r)) {
                    continue; // a crate-private trait (a sealed trait, an internal seam): not API
                }
                let self_name = type_base_name(&header.self_ty);
                let (subject, via_trait) = match self_name
                    .as_deref()
                    .and_then(|n| self.find_type(mi, n, false))
                {
                    // A local type: listed with it, and only when it is exported.
                    Some(r) => (r, false),
                    // A local type that cannot be told apart from another of the same name: not listed.
                    None if self_name.as_deref().is_some_and(|n| self.has_type(n)) => continue,
                    // A foreign or generic self type (`impl Source for Arc<T>`): listed with the trait.
                    None => match trait_ref {
                        Some(r) => (r, true),
                        None => continue,
                    },
                };
                let Some(listed) = paths.get(&subject) else {
                    continue;
                };
                for (path, alias) in listed {
                    let strings = match alias {
                        Some(a) => {
                            let at = if via_trait {
                                header.trait_at
                            } else {
                                header.self_at
                            };
                            impl_api(&renamed_impl(item, at, a))
                        }
                        None => impl_api(item),
                    };
                    for s in strings {
                        out.insert(prefixed(path, &s));
                    }
                }
            }
        }
        out
    }

    /// The type (or, with `traits`, the trait) named `name`: the only one in the crate, else the one in `from`.
    fn find_type(&self, from: usize, name: &str, traits: bool) -> Option<ItemRef> {
        let mut found = Vec::new();
        for (mi, m) in self.modules.iter().enumerate() {
            for (ii, item) in m.items.iter().enumerate() {
                let kind_ok = if traits {
                    item.kind == ItemKind::Trait
                } else {
                    is_type_kind(item.kind)
                };
                if kind_ok && item.name.as_deref() == Some(name) {
                    found.push(ItemRef {
                        module: mi,
                        item: ii,
                    });
                }
            }
        }
        match found.as_slice() {
            [one] => Some(*one),
            _ => found.into_iter().find(|r| r.module == from),
        }
    }

    /// True when the crate defines a type named `name` (in any module).
    fn has_type(&self, name: &str) -> bool {
        self.modules.iter().any(|m| {
            m.items
                .iter()
                .any(|i| is_type_kind(i.kind) && i.name.as_deref() == Some(name))
        })
    }

    /// Resolves a `pub use` path seen in module `from`: the private-module items it re-exports (with the name of a
    /// renaming re-export, `pub use imp::Settings as AppSettings`), and the `use` lines to list as they are (paths
    /// outside the crate or into public modules, anything unresolved).
    fn resolve(
        &self,
        from: usize,
        path: &str,
        depth: usize,
    ) -> (Vec<(ItemRef, Option<String>)>, Vec<String>) {
        let keep = || (Vec::new(), vec![path.to_string()]);
        if depth > 8 || path.starts_with("::") {
            return keep();
        }
        if let Some((target, alias)) = path.split_once(" as ") {
            let (items, lines) = self.resolve(from, target.trim(), depth + 1);
            return match (items.as_slice(), lines.is_empty()) {
                ([(r, _)], true) if alias.trim() != "_" => {
                    (vec![(*r, Some(alias.trim().to_string()))], Vec::new())
                }
                _ => keep(),
            };
        }
        let segs: Vec<&str> = path.split("::").collect();
        let Some((last, mods)) = segs.split_last() else {
            return keep();
        };
        let Some(target) = self.walk(from, mods) else {
            return keep();
        };
        let module = &self.modules[target];
        let named = |item: &Item| {
            item.vis == Vis::Public
                && matches!(
                    item.kind,
                    ItemKind::Fn
                        | ItemKind::Struct
                        | ItemKind::Enum
                        | ItemKind::Union
                        | ItemKind::Trait
                        | ItemKind::TypeAlias
                        | ItemKind::Const
                        | ItemKind::Static
                )
        };
        if *last == "*" {
            if module.public {
                return keep();
            }
            let mut items = Vec::new();
            let mut lines = Vec::new();
            for (ii, item) in module.items.iter().enumerate() {
                if named(item) {
                    items.push((
                        ItemRef {
                            module: target,
                            item: ii,
                        },
                        None,
                    ));
                } else if item.kind == ItemKind::Use && item.vis == Vis::Public {
                    for p in use_paths(item) {
                        let (i, l) = self.resolve(target, &p, depth + 1);
                        items.extend(i);
                        lines.extend(l);
                    }
                }
            }
            return (items, lines);
        }
        if let Some(ii) = module
            .items
            .iter()
            .position(|i| named(i) && i.name.as_deref() == Some(*last))
        {
            if module.public {
                return keep();
            }
            return (
                vec![(
                    ItemRef {
                        module: target,
                        item: ii,
                    },
                    None,
                )],
                Vec::new(),
            );
        }
        if module.children.contains_key(*last) {
            return keep();
        }
        for item in module
            .items
            .iter()
            .filter(|i| i.kind == ItemKind::Use && i.vis == Vis::Public)
        {
            for p in use_paths(item) {
                // The name the inner `pub use` exports: its alias, else its last segment.
                let leaf = match p.split_once(" as ") {
                    Some((_, alias)) => alias.trim(),
                    None => p.rsplit("::").next().unwrap_or(&p),
                };
                if leaf == *last {
                    let (items, lines) = self.resolve(target, &p, depth + 1);
                    // Seen from here, a renamed item is listed under the name this path uses.
                    let items = items
                        .into_iter()
                        .map(|(r, alias)| (r, alias.filter(|a| a != &self.name_of(r))))
                        .collect();
                    return (items, lines);
                }
            }
        }
        keep()
    }

    /// The declared name of an item.
    fn name_of(&self, r: ItemRef) -> String {
        self.item(r).name.clone().unwrap_or_default()
    }

    /// The module reached from `from` through `segs`; `None` when the path leaves the crate.
    fn walk(&self, from: usize, segs: &[&str]) -> Option<usize> {
        let (first, rest) = segs.split_first()?;
        let mut cur = match *first {
            "crate" => 0,
            "self" => from,
            "super" => self.modules[from].parent?,
            name => *self.modules[from].children.get(name)?,
        };
        for seg in rest {
            cur = match *seg {
                "self" => cur,
                "super" => self.modules[cur].parent?,
                name => *self.modules[cur].children.get(name)?,
            };
        }
        Some(cur)
    }

    /// The module paths, for tests.
    #[cfg(test)]
    fn module_paths(&self) -> Vec<String> {
        self.modules.iter().map(|m| m.path.join("::")).collect()
    }
}

/// The file of `mod name;` declared in a module whose children live in `children_dir`, and the directory of its own
/// children. A `#[path]` attribute is relative to `path_base`: the directory of the declaring file for a declaration
/// at the top of a file, or `children_dir` inside an inline `mod { .. }` block (the Rust reference's rules).
pub(crate) fn module_file(
    children_dir: &Path,
    path_base: &Path,
    name: &str,
    item: &Item,
) -> anyhow::Result<(PathBuf, PathBuf)> {
    let path_attr = item
        .attrs
        .iter()
        .find(|a| a.path() == "path")
        .and_then(|a| {
            a.group
                .trees
                .iter()
                .find_map(|t| t.token().filter(|t| t.kind == Kind::Literal))
                .map(|t| t.text.trim_matches('"').to_string())
        });
    if let Some(rel) = path_attr {
        let file = path_base.join(rel);
        let dir = if file.file_name().is_some_and(|f| f == "mod.rs") {
            file.parent().unwrap_or(children_dir).to_path_buf()
        } else {
            file.with_extension("")
        };
        return Ok((file, dir));
    }
    let flat = children_dir.join(format!("{name}.rs"));
    let nested = children_dir.join(name).join("mod.rs");
    let dir = children_dir.join(name);
    if flat.is_file() {
        Ok((flat, dir))
    } else if nested.is_file() {
        Ok((nested, dir))
    } else {
        bail!(
            "module `{name}`: neither {} nor {} exists",
            flat.display(),
            nested.display()
        )
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Listings: parsing and rendering.

/// Parses a rendered (or hand-written) listing into item strings: what is written is what is listed.
pub(crate) fn listing_items(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    listing_module(&lex(text), &[], &mut out);
    out
}

fn listing_module(trees: &[Tree], path: &[String], out: &mut BTreeSet<String>) {
    for item in parse_items(trees).into_iter().filter(|i| !i.is_test()) {
        let strings = match item.kind {
            ItemKind::Impl => impl_api(&item),
            ItemKind::MacroCall if macro_call_is_api(&item) => item_api(&item, &[]),
            ItemKind::MacroRules => item_api(&item, &[]),
            _ if item.vis != Vis::Public => Vec::new(),
            ItemKind::Use => use_paths(&item)
                .iter()
                .map(|p| use_line(&item.attrs, p))
                .collect(),
            ItemKind::Mod => {
                if let (Some(body), Some(name)) = (item.body(), item.name.as_ref()) {
                    let mut child = path.to_vec();
                    child.push(name.clone());
                    listing_module(&body.trees, &child, out);
                }
                item_api(&item, &[])
            }
            _ => item_api(&item, &[]),
        };
        for s in strings {
            out.insert(prefixed(path, &s));
        }
    }
}

/// The form of an item string that `check-contracts` compares: every type path reduced to its last segment
/// (`std::fmt::Display` = `Display`, `::serde::Serialize` = `Serialize`) and the `mut` binding of parameters dropped
/// (`mut self` = `self`). The module prefix and `pub use` lines are kept as they are: there the path is the API.
pub(crate) fn comparison_key(item: &str) -> String {
    let (_, rest) = split_prefix(item);
    let prefix = &item[..item.len() - rest.len()];
    let tokens = flatten(&lex(rest));
    if tokens.iter().any(|t| t.is_ident("use")) {
        return item.to_string();
    }
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let path_at = |k: usize| tokens.get(k).is_some_and(is_path_ident);
        let segment =
            is_path_ident(t) && tokens.get(i + 1).is_some_and(|n| n.is("::")) && path_at(i + 2);
        let leading_colons = t.is("::")
            && path_at(i + 1)
            && !out.last().is_some_and(|p| is_path_ident(p) || p.is(">"));
        let mut_binding = t.is_ident("mut") && out.last().is_some_and(|p| p.is("(") || p.is(","));
        if segment {
            i += 2;
        } else {
            if !leading_colons && !mut_binding {
                out.push(t.clone());
            }
            i += 1;
        }
    }
    format!("{prefix}{}", join_tokens(&out))
}

/// The paths of an item string in order, as segment lists (`impl fmt::Display for E {}` -> `[fmt, Display]`, `[E]`),
/// found exactly where [`comparison_key`] reduces a path to its last segment. Leading `::` is dropped.
fn type_paths(item: &str) -> Vec<Vec<String>> {
    let (_, rest) = split_prefix(item);
    let tokens = flatten(&lex(rest));
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        let after_qualified = i > 0 && tokens[i - 1].is("::") && i > 1 && tokens[i - 2].is(">");
        if is_path_ident(t) && !after_qualified {
            let mut segs = vec![t.text.clone()];
            while tokens.get(i + 1).is_some_and(|n| n.is("::"))
                && tokens.get(i + 2).is_some_and(is_path_ident)
            {
                segs.push(tokens[i + 2].text.clone());
                i += 2;
            }
            out.push(segs);
        }
        i += 1;
    }
    out
}

/// True when two item strings with the same [`comparison_key`] spell every path compatibly: for each pair of paths,
/// one is a suffix of the other (`Display`, `fmt::Display`, `std::fmt::Display`), ignoring a leading `crate`, `self`
/// or `super`. `io::Result` and `anyhow::Result` are not compatible.
pub(crate) fn paths_compatible(a: &str, b: &str) -> bool {
    fn trimmed(p: &[String]) -> &[String] {
        let skip = p
            .iter()
            .take_while(|s| matches!(s.as_str(), "crate" | "self" | "super"))
            .count();
        &p[skip.min(p.len().saturating_sub(1))..]
    }
    let (pa, pb) = (type_paths(a), type_paths(b));
    pa.len() == pb.len()
        && pa.iter().zip(&pb).all(|(x, y)| {
            let (x, y) = (trimmed(x), trimmed(y));
            let (short, long) = if x.len() <= y.len() { (x, y) } else { (y, x) };
            long.ends_with(short)
        })
}

/// An identifier that can be a path segment (not a keyword other than `crate`, `self`, `super` and `Self`).
fn is_path_ident(t: &Token) -> bool {
    t.kind == Kind::Ident
        && (!is_keyword(&t.text) || matches!(t.text.as_str(), "crate" | "self" | "super" | "Self"))
}

/// Splits an item string into its module path and the item text.
fn split_prefix(item: &str) -> (Vec<String>, &str) {
    if let Some(rest) = item.strip_prefix('[')
        && let Some(end) = rest.find("] ")
    {
        let path = &rest[..end];
        let valid = !path.is_empty()
            && path
                .split("::")
                .all(|s| !s.is_empty() && s.chars().all(|c| c.is_alphanumeric() || c == '_'));
        if valid {
            return (
                path.split("::").map(str::to_string).collect(),
                &rest[end + 2..],
            );
        }
    }
    (Vec::new(), item)
}

/// One printed entry: a single item, or a header with the members of every item that shares it.
struct Entry {
    sort: (u8, String, u8, String),
    /// Attribute trees (`#` + group pairs), printed on their own lines.
    attrs: Vec<Tree>,
    /// The rest of the header (or of the whole item, for an item without a trailing brace group).
    rest: Vec<Tree>,
    /// `Some` when the item ends with a brace group: the members of every item sharing the header.
    members: Option<Vec<Vec<Tree>>>,
    /// Members are separated by commas (struct, union, enum, brace macro) rather than terminated by `;`.
    comma_style: bool,
    /// How many items share the header.
    items: usize,
    /// The whole item without its attributes, for printing a lone short item on one line.
    single_line: String,
}

/// Renders item strings as a listing block (without the fences); [`listing_items`] parses it back to the same set.
pub(crate) fn render_listing(items: &[String]) -> String {
    let mut by_module: BTreeMap<Vec<String>, Vec<String>> = BTreeMap::new();
    for item in items {
        let (path, text) = split_prefix(item);
        by_module.entry(path).or_default().push(text.to_string());
    }
    let mut out = String::new();
    render_module(&by_module, &[], 0, &mut out);
    out
}

fn render_module(
    by_module: &BTreeMap<Vec<String>, Vec<String>>,
    path: &[String],
    depth: usize,
    out: &mut String,
) {
    let ind = "    ".repeat(depth);
    let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
    let mut decls: BTreeMap<String, String> = BTreeMap::new();
    for item_text in by_module.get(path).map(Vec::as_slice).unwrap_or(&[]) {
        let trees = lex(item_text);
        let parsed = parse_items(&trees);
        let item = parsed.first();
        if let Some(it) = item.filter(|i| i.kind == ItemKind::Mod && i.body().is_none()) {
            decls.insert(it.name.clone().unwrap_or_default(), item_text.clone());
            continue;
        }
        let (subject, rank) = match item {
            Some(i) if i.kind == ItemKind::Use => (join(&i.trees), 0),
            Some(i) if i.kind == ItemKind::Impl => {
                let h = ImplHeader::parse(i.head());
                let name = type_base_name(&h.self_ty)
                    .or_else(|| h.trait_path.as_deref().and_then(type_base_name))
                    .unwrap_or_default();
                (name, if h.trait_path.is_some() { 3 } else { 2 })
            }
            Some(i) => (
                i.name
                    .clone()
                    .or_else(|| i.macro_name().map(str::to_string))
                    .unwrap_or_default(),
                1,
            ),
            None => (item_text.clone(), 1),
        };
        let (key_trees, member) = match trees.last().and_then(|t| t.group_of(Delim::Brace)) {
            Some(g) => (&trees[..trees.len() - 1], Some(g.trees.clone())),
            None => (&trees[..], None),
        };
        let key = join(key_trees);
        let kind = item.map(|i| i.kind);
        let after = after_attrs(key_trees);
        let entry = entries.entry(key.clone()).or_insert_with(|| Entry {
            sort: (u8::from(rank != 0), subject.to_lowercase(), rank, key),
            attrs: key_trees[..after].to_vec(),
            rest: key_trees[after..].to_vec(),
            members: member.as_ref().map(|_| Vec::new()),
            comma_style: matches!(
                kind,
                Some(ItemKind::Struct | ItemKind::Union | ItemKind::Enum | ItemKind::MacroCall)
            ),
            items: 0,
            single_line: join(&trees[after..]),
        });
        entry.items += 1;
        if let (Some(list), Some(m)) = (entry.members.as_mut(), member) {
            list.extend(split_top_level(&m, true, kind == Some(ItemKind::Enum)));
        }
    }
    let mut sorted: Vec<&Entry> = entries.values().collect();
    sorted.sort_by(|a, b| a.sort.cmp(&b.sort));
    for e in sorted {
        for attr in e.attrs.chunks(2) {
            out.push_str(&format!("{ind}{}\n", join(attr)));
        }
        let rest = join(&e.rest);
        match &e.members {
            None => out.push_str(&format!("{ind}{rest}\n")),
            Some(_) if e.items == 1 && ind.len() + e.single_line.len() <= WIDTH => {
                out.push_str(&format!("{ind}{}\n", e.single_line));
            }
            Some(members) if members.is_empty() => out.push_str(&format!("{ind}{rest} {{}}\n")),
            Some(members) => {
                out.push_str(&format!("{ind}{rest} {{\n"));
                for m in members {
                    let mut line = join(m);
                    if e.comma_style && !line.ends_with(',') {
                        line.push(',');
                    }
                    out.push_str(&format!("{ind}    {line}\n"));
                }
                out.push_str(&format!("{ind}}}\n"));
            }
        }
    }
    // Child modules: every path one level below this one, plus declarations without content.
    let mut children: BTreeSet<String> = decls.keys().cloned().collect();
    for p in by_module.keys() {
        if p.len() > path.len() && p.starts_with(path) {
            children.insert(p[path.len()].clone());
        }
    }
    for name in children {
        let mut child = path.to_vec();
        child.push(name.clone());
        let has_content = by_module.keys().any(|p| p.starts_with(&child));
        let decl = decls
            .get(&name)
            .cloned()
            .unwrap_or_else(|| format!("pub mod {name};"));
        let trees = lex(&decl);
        let (attrs, after) = take_attrs(&trees, 0);
        for a in &attrs {
            out.push_str(&ind);
            out.push_str(&join(&a.to_trees()));
            out.push('\n');
        }
        let head = match trees.last() {
            Some(t) if t.is(";") => &trees[after..trees.len() - 1],
            _ => &trees[after..],
        };
        if has_content {
            out.push_str(&format!("{ind}{} {{\n", join(head)));
            render_module(by_module, &child, depth + 1, out);
            out.push_str(&format!("{ind}}}\n"));
        } else {
            out.push_str(&format!("{ind}{};\n", join(head)));
        }
    }
}

fn after_attrs(trees: &[Tree]) -> usize {
    take_attrs(trees, 0).1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::TempTree;

    fn api_of(files: &[(&str, &str)]) -> Vec<String> {
        let t = TempTree::new("api", files);
        CrateSource::load(&t.0.join("src/lib.rs"))
            .unwrap()
            .api()
            .into_iter()
            .collect()
    }

    fn round_trip(items: &[String]) {
        let rendered = render_listing(items);
        let back: Vec<String> = listing_items(&rendered).into_iter().collect();
        assert_eq!(back, items, "rendered:\n{rendered}");
    }

    const LIB: &str = r#"
//! Crate docs.
#![expect(unused)]

mod api;
pub mod guard;
mod pending;
#[cfg(feature = "fake")]
pub mod fake;
#[cfg(test)]
mod tests;

pub use api::CoreApi;
pub use pending::{Pending, Resolver as R2, helper};
pub use cb_types::settings::*;

/// Errors for the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreError {
    /// Short title.
    pub title: String,
    pub detail: String,
    retry_count: u32,
}

impl CoreError {
    /// The title used for a stopped core.
    pub const CORE_STOPPED_TITLE: &'static str = "Core stopped";

    #[must_use]
    pub fn new(
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self { title: title.into(), detail: detail.into(), retry_count: 0 }
    }

    fn private_helper(&self) {}
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.title)
    }
}

pub(crate) fn internal() {}

#[macro_export]
macro_rules! exported { () => {}; }
macro_rules! local { () => {}; }
"#;

    const API: &str = r#"
use crate::Pending;

/// The contract.
pub trait CoreApi: Send + Sync + 'static {
    /// Subscribes.
    fn subscribe(&self) -> Pending<u32>;
    fn with_default(&self) -> u32 {
        1
    }
    type Out: Clone;
}
"#;

    const PENDING: &str = r#"
#[derive(Debug)]
pub struct Pending<T>(Arc<T>);
pub struct Resolver;
pub fn helper(x: u32) -> u32 { x }
impl<T: Send> Pending<T> {
    pub fn ready(v: T) -> Self { todo!() }
    pub(crate) fn hidden(&self) {}
}
impl<T> Clone for Pending<T> { fn clone(&self) -> Self { todo!() } }
impl Iterator for Resolver { type Item = u8; fn next(&mut self) -> Option<u8> { None } }
"#;

    const GUARD: &str = r#"
use std::cell::Cell;
pub const CAUGHT_UPSTREAM: &[&str] = &["markdown-1."];
thread_local! { static IS_MAIN: Cell<bool> = const { Cell::new(false) }; }
pub fn is_fatal(main: bool) -> bool { main }
mod inner;
pub use inner::*;
#[cfg(test)]
mod tests { pub fn t() {} }
"#;

    const INNER: &str =
        "pub enum Kind { A = 1, #[serde(rename = \"b\")] B(u8), C { x: u8 } }\nfn private() {}";

    const FAKE: &str = "pub fn start() {}\n#[derive(Default)]\npub struct FakeScript { pub entries: Vec<u32>, pub(crate) x: u8 }";

    fn sample() -> Vec<String> {
        api_of(&[
            ("src/lib.rs", LIB),
            ("src/api.rs", API),
            ("src/pending.rs", PENDING),
            ("src/guard.rs", GUARD),
            ("src/guard/inner.rs", INNER),
            ("src/fake/mod.rs", FAKE),
        ])
    }

    #[test]
    fn extracts_the_public_api() {
        let got = sample();
        let want = [
            "#[cfg(feature = \"fake\")] pub mod fake;",
            "#[derive(Clone, Debug, PartialEq, Eq)] pub struct CoreError { pub title: String, pub detail: String, .. }",
            "#[derive(Debug)] pub struct Pending<T>(_);",
            "#[macro_export] macro_rules! exported {}",
            "[fake] #[derive(Default)] pub struct FakeScript { pub entries: Vec<u32>, .. }",
            "[fake] pub fn start();",
            "[guard] pub const CAUGHT_UPSTREAM: &[&str];",
            "[guard] pub enum Kind { A = 1, #[serde(rename = \"b\")] B(u8), C { x: u8 } }",
            "[guard] pub fn is_fatal(main: bool) -> bool;",
            "impl CoreError { pub const CORE_STOPPED_TITLE: &'static str; }",
            "impl CoreError { pub fn new(title: impl Into<String>, detail: impl Into<String>) -> Self; }",
            "impl std::fmt::Display for CoreError {}",
            "impl<T: Send> Pending<T> { pub fn ready(v: T) -> Self; }",
            "impl<T> Clone for Pending<T> {}",
            // `pub use pending::Resolver as R2`: the struct and its impls under the exported name.
            "impl Iterator for R2 {}",
            "impl Iterator for R2 { type Item = u8; }",
            "pub fn helper(x: u32) -> u32;",
            "pub mod guard;",
            "pub struct R2;",
            "pub trait CoreApi: Send + Sync + 'static { fn subscribe(&self) -> Pending<u32>; }",
            "pub trait CoreApi: Send + Sync + 'static { fn with_default(&self) -> u32; }",
            "pub trait CoreApi: Send + Sync + 'static { type Out: Clone; }",
            "pub trait CoreApi: Send + Sync + 'static {}",
            "pub use cb_types::settings::*;",
        ];
        let mut want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
        want.sort();
        assert_eq!(got, want);
    }

    #[test]
    fn rendered_listing_round_trips() {
        let items = sample();
        round_trip(&items);
        let rendered = render_listing(&items);
        assert!(
            rendered.contains("pub trait CoreApi: Send + Sync + 'static {\n    fn subscribe"),
            "{rendered}"
        );
        assert!(
            rendered.contains("#[cfg(feature = \"fake\")]\npub mod fake {\n"),
            "{rendered}"
        );
        assert!(rendered.starts_with("pub use"), "{rendered}");
    }

    #[test]
    fn long_items_break_and_still_round_trip() {
        let items = vec![
            "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)] #[serde(rename_all = \"snake_case\")] pub enum SourceId { OpenAlex, Wikipedia, Wikiquote, Wikidata, Sep, Iep, OpenLibrary, Gutenberg, Crossref }".to_string(),
            "[m] pub struct Big { pub alpha: std::collections::HashMap<String, Vec<u32>>, pub beta: Option<Box<dyn Fn(u32) -> u32 + Send>>, .. }".to_string(),
            "[m] pub mod n;".to_string(),
            "[m::n] pub mod o;".to_string(),
            "[m::n::o] pub fn deep();".to_string(),
            "pub mod m;".to_string(),
            "impl Foo { pub type A = HashMap<K, V>; }".to_string(),
            "impl Foo { pub fn b(); }".to_string(),
            "unsafe impl Send for Foo {}".to_string(),
            "id!(EntryId, RefinementId);".to_string(),
            "foo! { a, b }".to_string(),
        ];
        let mut items = items;
        items.sort();
        round_trip(&items);
        let rendered = render_listing(&items);
        assert!(
            rendered.contains("pub enum SourceId {\n    OpenAlex,\n"),
            "{rendered}"
        );
        assert!(
            rendered.contains("pub mod m {\n    pub struct Big {\n        pub alpha:"),
            "{rendered}"
        );
        assert!(
            rendered.contains("    pub mod n {\n        pub mod o {\n            pub fn deep();"),
            "{rendered}"
        );
    }

    #[test]
    fn hand_written_listing_is_parsed_leniently() {
        let md = r#"
pub fn sampling(task: TaskKind) -> Sampling;   // re-exported from private presets
pub use out::{QuoteOut, EntityOut};
pub mod catalog {
    pub const CATALOG_SYSTEM: &str;
    pub fn prefix(note: &str, tag_vocab: &[String]) -> Vec<ChatMessage>;
}
#[derive(Clone)] pub struct OllamaClient { /* Arc<..> */ }
impl OllamaClient {
    pub fn new(base_url: &str) -> Result<Self, OllamaError>;           // implemented
}
id!(EntryId, RefinementId, ResourceId);
"#;
        let got: Vec<String> = listing_items(md).into_iter().collect();
        assert_eq!(
            got,
            [
                "#[derive(Clone)] pub struct OllamaClient { .. }",
                "[catalog] pub const CATALOG_SYSTEM: &str;",
                "[catalog] pub fn prefix(note: &str, tag_vocab: &[String]) -> Vec<ChatMessage>;",
                "id!(EntryId, RefinementId, ResourceId);",
                "impl OllamaClient { pub fn new(base_url: &str) -> Result<Self, OllamaError>; }",
                "pub fn sampling(task: TaskKind) -> Sampling;",
                "pub mod catalog;",
                "pub use out::EntityOut;",
                "pub use out::QuoteOut;",
            ]
        );
    }

    #[test]
    fn module_tree_follows_files() {
        let t = TempTree::new(
            "api",
            &[
                (
                    "src/lib.rs",
                    "pub mod a; mod b { pub mod c; } #[cfg(test)] mod t;",
                ),
                ("src/a.rs", "pub mod x;"),
                ("src/a/x.rs", ""),
                ("src/b/c.rs", ""),
            ],
        );
        let k = CrateSource::load(&t.0.join("src/lib.rs")).unwrap();
        assert_eq!(k.module_paths(), ["", "a", "a::x", "b", "b::c"]);
        let missing = TempTree::new("api", &[("src/lib.rs", "mod gone;")]);
        let err = CrateSource::load(&missing.0.join("src/lib.rs"))
            .err()
            .unwrap();
        assert!(err.to_string().contains("module `gone`"), "{err}");
    }

    #[test]
    fn renamed_reexports_list_the_item_under_the_new_name() {
        let got = api_of(&[
            (
                "src/lib.rs",
                "mod imp; pub use imp::Settings as AppSettings; pub use imp::open as open_settings; \
                 pub use imp::Source as Src; pub use imp::Again; pub use std::io::Error as IoError; \
                 pub mod public; pub use public::Kind as K; pub use imp::Settings as _;",
            ),
            (
                "src/imp.rs",
                "pub struct Settings { pub width: u32 }\nimpl Settings { pub fn load() -> Self { todo!() } }\n\
                 impl Default for Settings { fn default() -> Self { todo!() } }\n\
                 pub fn open() {}\npub trait Source {}\nimpl<T: Source> Source for Box<T> {}\n\
                 pub use self::inner::Deep as Again;\nmod inner { pub struct Deep; }\n",
            ),
            ("src/public.rs", "pub enum Kind { A }"),
        ]);
        assert_eq!(
            got,
            [
                "[public] pub enum Kind { A }",
                "impl AppSettings { pub fn load() -> Self; }",
                "impl Default for AppSettings {}",
                "impl<T: Source> Src for Box<T> {}",
                "pub fn open_settings();",
                "pub mod public;",
                "pub struct Again;",
                "pub struct AppSettings { pub width: u32 }",
                "pub trait Src {}",
                "pub use imp::Settings as _;",
                "pub use public::Kind as K;",
                "pub use std::io::Error as IoError;",
            ]
        );
    }

    #[test]
    fn impls_of_private_types_and_private_traits_are_not_api() {
        let got = api_of(&[
            (
                "src/lib.rs",
                "pub trait Source {}\nmod sealed { pub trait Sealed {} }\npub mod sources;\nmod other;\n\
                 pub struct Open;\nimpl sealed::Sealed for Open {}\nimpl Source for Open {}\n\
                 impl Source for String {}\n",
            ),
            (
                "src/sources.rs",
                "use crate::Source;\nstruct Disabled;\nimpl Source for Disabled {}\n\
                 pub(super) struct Fake;\nimpl Source for Fake {}\n\
                 pub fn source() -> Box<dyn Source> { Box::new(Disabled) }\n",
            ),
            (
                "src/other.rs",
                "struct Disabled;\nimpl crate::Source for Disabled {}\n",
            ),
        ]);
        assert_eq!(
            got,
            [
                "[sources] pub fn source() -> Box<dyn Source>;",
                "impl Source for Open {}",
                "impl Source for String {}",
                "pub mod sources;",
                "pub struct Open;",
                "pub trait Source {}",
            ]
        );
    }

    #[test]
    fn inner_cfg_attributes_and_path_attributes() {
        let got = api_of(&[
            (
                "src/lib.rs",
                "pub mod fake;\nmod tests;\npub mod nested { #![cfg(test)] pub fn t() {} }\n\
                 #[path = \"impls/real.rs\"]\npub mod real;\npub mod outer;\n",
            ),
            (
                "src/fake.rs",
                "#![cfg(feature = \"fake\")]\npub struct FakeCore { #[cfg(test)] pub calls: u32, pub x: u8 }\n",
            ),
            ("src/tests.rs", "#![cfg(test)]\npub fn helper() {}\n"),
            ("src/impls/real.rs", "pub fn f() {}\n"),
            (
                "src/outer.rs",
                "#[path = \"deep.rs\"]\npub mod a;\npub mod b { #[path = \"x.rs\"] pub mod c; }\n",
            ),
            ("src/deep.rs", "pub fn d() {}\n"),
            ("src/outer/b/x.rs", "pub fn x() {}\n"),
        ]);
        assert_eq!(
            got,
            [
                "#[cfg(feature = \"fake\")] pub mod fake;",
                "[fake] pub struct FakeCore { pub x: u8 }",
                "[outer::a] pub fn d();",
                "[outer::b::c] pub fn x();",
                "[outer::b] pub mod c;",
                "[outer] pub mod a;",
                "[outer] pub mod b;",
                "[real] pub fn f();",
                "pub mod real;",
                "pub mod outer;",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
        );
    }

    #[test]
    fn path_spellings_are_compatible_only_as_suffixes() {
        let yes = [
            ("impl Display for E {}", "impl std::fmt::Display for E {}"),
            (
                "pub fn f() -> crate::types::Id;",
                "pub fn f() -> types::Id;",
            ),
            (
                "pub fn g() -> <T as ::core::ops::Add>::Output;",
                "pub fn g() -> <T as Add>::Output;",
            ),
        ];
        for (a, b) in yes {
            assert_eq!(comparison_key(a), comparison_key(b), "{a} / {b}");
            assert!(paths_compatible(a, b), "{a} / {b}");
        }
        let no = [
            (
                "pub fn save(&self) -> std::io::Result<()>;",
                "pub fn save(&self) -> anyhow::Result<()>;",
            ),
            (
                "impl From<io::Error> for E {}",
                "impl From<rusqlite::Error> for E {}",
            ),
        ];
        for (a, b) in no {
            assert_eq!(comparison_key(a), comparison_key(b), "{a} / {b}");
            assert!(!paths_compatible(a, b), "{a} / {b}");
        }
    }

    #[test]
    fn reexport_chains_and_globs_resolve() {
        let got = api_of(&[
            (
                "src/lib.rs",
                "mod a; pub use a::*; pub use a::deep::Leaf; mod reexp { pub use cb_types::Thing; } pub use reexp::Thing;",
            ),
            (
                "src/a.rs",
                "pub fn f() {} pub(crate) fn g() {} pub mod deep; pub use self::hidden::H; mod hidden { pub struct H; }",
            ),
            ("src/a/deep.rs", "pub struct Leaf;"),
        ]);
        // `a` is private, so `a::deep` is too: `Leaf` is listed where it is re-exported.
        assert_eq!(
            got,
            [
                "pub fn f();",
                "pub struct H;",
                "pub struct Leaf;",
                "pub use cb_types::Thing;",
            ]
        );
    }
}
