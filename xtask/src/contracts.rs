//! `cargo xtask check-contracts` and `cargo xtask contracts [--write]` (DESIGN §3.2, §13 `devtools`):
//!
//! - the public API of `cb-types`, `cb-api` and every crate's `lib.rs` exports, diffed against `docs/contracts.md`;
//! - the `.set_value(` guard: in `cb-ui-editor`, only [`SET_VALUE_ALLOWED_FILE`] may call it (it clears undo history);
//! - the lifecycle guard: `.unload(` / `.load(` on `OllamaClient` in non-test code outside [`LIFECYCLE_GATE_FILE`]
//!   fails (§7.4: one gate decides every unload and every possibly-loading request).
//!
//! In `docs/contracts.md` a crate's section starts with the heading `## <crate>`; its listing is the first ` ```rust `
//! fenced block in that section (one public item signature per line or item). Prose and notes around the block are
//! kept as they are by `--write`; a listing that already matches the code is left exactly as written, and the `//`
//! annotations of a listing that is regenerated stay with the lines they annotate (see [`render`]).
//!
//! The listing format (what an item string is, how private fields and re-exports are shown) is described in the
//! private `api` module: in short, every public item of the crate in canonical one-line form, prefixed with its module
//! path (`[gate] pub fn ...`); `contracts --write` renders them as nested `pub mod` blocks. Hand-written listings are
//! parsed leniently (comments ignored), so a crate's first check after hand-editing shows exactly which items differ.
//!
//! The lifecycle guard has no type information, so it goes by call shape: outside the gate, every method call
//! `.unload(a, b)` (two arguments, as `OllamaClient::unload(&self, model, timeout)`) and `.load(a, b, c)` (three, as
//! `OllamaClient::load(&self, model, &LoadOptions, KeepAlive)`) is a finding whatever the receiver, as are
//! `OllamaClient::{load, unload}(..)` path calls. Atomics (`load(Ordering)`) and `ArcSwap::load()` have other arities.
//! The one exception is a receiver known to be another type with its own `load` / `unload` (cb-llm's `ModelGate`, a
//! store or an index): a name declared with such a type in the workspace's non-test code (a field, parameter or
//! annotated binding, a binding initialised from one, or a function returning one) that is never declared as an
//! `OllamaClient`, or `self` inside such a type's `impl`. Dev-only crates (cb-testkit) are not scanned: only tests
//! link them. Test code (`#[cfg(test)]` items, fields, arms and statements, `#![cfg(test)]` modules and files, and
//! the files of out-of-line test modules) is not scanned either.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::Context;

use crate::api::{
    CrateSource, comparison_key, listing_items, module_file, paths_compatible, render_listing,
};
use crate::items::{
    ImplHeader, ItemKind, is_test_only, parse_items, strip_test_code, type_base_name,
};
use crate::lex::{Delim, Kind, Tree, flatten, is_keyword, join, lex};
use crate::scan;

/// The contracts file, relative to the workspace root.
pub const CONTRACTS_FILE: &str = "docs/contracts.md";
/// The only file allowed to call `OllamaClient::unload` / `::load`, relative to the workspace root.
pub const LIFECYCLE_GATE_FILE: &str = "crates/cb-llm/src/gate.rs";
/// The only `cb-ui-editor` file allowed to call `.set_value(`, relative to the workspace root (document load and
/// external reload).
pub const SET_VALUE_ALLOWED_FILE: &str = "ui/cb-ui-editor/src/essay/load.rs";

/// The client type whose `load` / `unload` the lifecycle guard watches.
const CLIENT: &str = "OllamaClient";

/// One crate's public API listing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApiListing {
    /// Package name (`cb-core`).
    pub krate: String,
    /// Normalized public item signatures (whitespace collapsed, bodies and doc comments removed), sorted.
    pub items: Vec<String>,
}

/// The difference between the listing in `docs/contracts.md` and the code, for one crate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApiDiff {
    /// Package name.
    pub krate: String,
    /// In the code, not in the contracts file.
    pub added: Vec<String>,
    /// In the contracts file, not in the code.
    pub removed: Vec<String>,
}

/// A guard hit: a forbidden call site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The file, relative to the workspace root.
    pub path: PathBuf,
    /// 1-based line.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.path.display(), self.line, self.message)
    }
}

/// The package name in `crate_dir/Cargo.toml` (`name = ".."` under `[package]`), else the directory name.
fn package_name(crate_dir: &Path) -> anyhow::Result<String> {
    let manifest = crate_dir.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        if let Some(value) = line
            .strip_prefix("name")
            .map(str::trim_start)
            .and_then(|r| r.strip_prefix('='))
        {
            return Ok(value.trim().trim_matches('"').to_string());
        }
    }
    Ok(crate_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// Extracts the public API of the crate in `crate_dir` from its sources (`lib.rs` and the modules it exports).
///
/// # Errors
///
/// A source file cannot be read.
pub fn extract(crate_dir: &Path) -> anyhow::Result<ApiListing> {
    let krate = package_name(crate_dir)?;
    extract_lib(&krate, &crate_dir.join("src").join("lib.rs"))
}

/// Extracts the public API of the library whose root file is `lib_rs`, listed under the package name `krate`.
///
/// # Errors
///
/// A source file cannot be read, or a declared module has no file.
pub fn extract_lib(krate: &str, lib_rs: &Path) -> anyhow::Result<ApiListing> {
    let items = CrateSource::load(lib_rs)
        .with_context(|| format!("extracting the public API of {krate}"))?
        .api()
        .into_iter()
        .collect();
    Ok(ApiListing {
        krate: krate.to_string(),
        items,
    })
}

/// The listings of every workspace member with a library target, sorted by package name.
///
/// # Errors
///
/// `cargo metadata` failed or a source file cannot be read.
pub fn workspace_listings(root: &Path) -> anyhow::Result<Vec<ApiListing>> {
    let meta = crate::metadata::load(root)?;
    let mut libs: Vec<(&str, &Path)> = meta
        .packages
        .iter()
        .filter_map(|p| {
            p.lib_target()
                .map(|t| (p.name.as_str(), t.src_path.as_path()))
        })
        .collect();
    libs.sort();
    libs.into_iter()
        .map(|(name, lib)| extract_lib(name, lib))
        .collect()
}

/// One `## <crate>` section of the contracts file, as line indices.
struct Section {
    krate: String,
    /// The heading line.
    heading: usize,
    /// One past the last line of the section.
    end: usize,
    /// The ` ```rust ` line and its closing fence, if the section has a listing.
    block: Option<(usize, usize)>,
}

fn crate_heading(line: &str) -> Option<String> {
    let rest = line.strip_prefix("## ")?;
    let word = rest.split_whitespace().next()?.trim_matches('`');
    let mut chars = word.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    valid.then(|| word.to_string())
}

fn sections(lines: &[&str]) -> Vec<Section> {
    // Headings (level 1 or 2) outside fenced blocks.
    let mut headings: Vec<usize> = Vec::new();
    let mut in_fence = false;
    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if !in_fence && (line.starts_with("# ") || line.starts_with("## ")) {
            headings.push(i);
        }
    }
    let mut out = Vec::new();
    for (n, &h) in headings.iter().enumerate() {
        let Some(krate) = crate_heading(lines[h]) else {
            continue;
        };
        let end = headings.get(n + 1).copied().unwrap_or(lines.len());
        let open = (h + 1..end).find(|&i| lines[i].trim_end() == "```rust");
        let block = open.and_then(|o| {
            (o + 1..end)
                .find(|&i| lines[i].trim_end() == "```")
                .map(|c| (o, c))
        });
        out.push(Section {
            krate,
            heading: h,
            end,
            block,
        });
    }
    out
}

/// Parses the per-crate listings out of the contracts file's Markdown.
pub fn parse_contracts(markdown: &str) -> Vec<ApiListing> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    // Only a crate's first section counts (as in `render`).
    for s in sections(&lines) {
        if !seen.insert(s.krate.clone()) {
            continue;
        }
        let Some((open, close)) = s.block else {
            continue;
        };
        let text = lines[open + 1..close].join("\n");
        out.push(ApiListing {
            krate: s.krate,
            items: listing_items(&text).into_iter().collect(),
        });
    }
    out
}

/// Diffs the documented listings against the extracted ones; crates without differences are omitted.
///
/// Two item strings match when they are equal, or when their [`comparison_key`]s are equal (parameter `mut` bindings
/// do not count) and every type path is spelled compatibly: one spelling is a suffix of the other (`Display`,
/// `fmt::Display` and `std::fmt::Display` match; `io::Result` and `anyhow::Result` do not).
pub fn diff(documented: &[ApiListing], actual: &[ApiListing]) -> Vec<ApiDiff> {
    /// Comparison key -> item strings, per crate.
    type Keyed<'a> = BTreeMap<String, Vec<&'a str>>;
    fn keyed(listings: &[ApiListing]) -> BTreeMap<&str, Keyed<'_>> {
        listings
            .iter()
            .map(|l| {
                let mut items: Keyed<'_> = BTreeMap::new();
                for i in &l.items {
                    items.entry(comparison_key(i)).or_default().push(i.as_str());
                }
                (l.krate.as_str(), items)
            })
            .collect()
    }
    let doc = keyed(documented);
    let act = keyed(actual);
    let mut names: Vec<&str> = actual.iter().map(|l| l.krate.as_str()).collect();
    names.extend(
        documented
            .iter()
            .map(|l| l.krate.as_str())
            .filter(|k| !act.contains_key(k)),
    );
    let empty = BTreeMap::new();
    let mut out = Vec::new();
    let mut done = BTreeSet::new();
    for name in names {
        if !done.insert(name) {
            continue;
        }
        let d = doc.get(name).unwrap_or(&empty);
        let a = act.get(name).unwrap_or(&empty);
        let mut added: Vec<String> = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        let keys: BTreeSet<&String> = d.keys().chain(a.keys()).collect();
        for key in keys {
            let mut ds: Vec<&str> = d.get(key).cloned().unwrap_or_default();
            let mut acts: Vec<&str> = a.get(key).cloned().unwrap_or_default();
            // Identical strings first, then compatible spellings.
            for same in [true, false] {
                ds.retain(|x| {
                    let matched = acts
                        .iter()
                        .position(|y| if same { x == y } else { paths_compatible(x, y) });
                    match matched {
                        Some(p) => {
                            acts.remove(p);
                            false
                        }
                        None => true,
                    }
                });
            }
            removed.extend(ds.into_iter().map(str::to_string));
            added.extend(acts.into_iter().map(str::to_string));
        }
        added.sort();
        removed.sort();
        if !added.is_empty() || !removed.is_empty() {
            out.push(ApiDiff {
                krate: name.to_string(),
                added,
                removed,
            });
        }
    }
    out
}

/// The listing block lines for `listing` (without fences).
fn block_lines(listing: &ApiListing) -> Vec<String> {
    render_listing(&listing.items)
        .lines()
        .map(str::to_string)
        .collect()
}

/// Splits a listing line into its code and its `//` comment (a `//` inside a string literal is code).
fn split_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
        } else if c == '"' {
            in_string = true;
        } else if line[i..].starts_with("//") {
            return (&line[..i], Some(&line[i..]));
        }
    }
    (line, None)
}

/// The canonical code of a listing line, for matching written lines with regenerated ones: comments and spacing do
/// not count, and braces without a public field match whether written `{ /* private */ }` or rendered `{ .. }`.
fn line_key(code: &str) -> String {
    join(&lex(code))
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .replace("{..}", "{}")
}

/// `{` minus `}` in a line's code, outside string literals and `/* */` comments.
fn brace_delta(code: &str) -> i32 {
    let mut delta = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        if in_string {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_string = true,
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = ' ';
                for d in chars.by_ref() {
                    if prev == '*' && d == '/' {
                        break;
                    }
                    prev = d;
                }
            }
            '{' => delta += 1,
            '}' => delta -= 1,
            _ => {}
        }
    }
    delta
}

/// For each line, the keys of the lines whose braces enclose it (`impl Foo {` for its members), so that equal lines
/// of different items (`pub fn new() -> Self;` in two impls) keep their own annotations.
fn contexts<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut stack: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for line in lines {
        let (code, _) = split_comment(line);
        out.push(stack.join("\n"));
        let delta = brace_delta(code);
        for _ in 0..delta.max(0) {
            stack.push(line_key(code));
        }
        for _ in 0..(-delta).max(0) {
            stack.pop();
        }
    }
    out
}

/// One code line of a written listing block.
struct WrittenLine<'a> {
    /// The line without its indentation and trailing whitespace.
    text: &'a str,
    /// Its `//` comment, if any.
    comment: Option<&'a str>,
    key: String,
    context: String,
    /// The comment lines written right above it.
    leading: Vec<&'a str>,
}

impl WrittenLine<'_> {
    /// True when the line carries a note: a `//` comment or a `/* */` inside its code.
    fn annotated(&self) -> bool {
        self.comment.is_some() || self.text.contains("/*")
    }
}

/// The regenerated lines `new` of a listing with the annotations of its written text `old` carried over. A written
/// line whose code matches a regenerated line (same item first, see `contexts`) keeps its comment lines above it, and
/// with `verbatim` replaces the regenerated line as written (inline `/* */` notes, alignment and `//` comment
/// included); without `verbatim` only its `//` comment is appended to the regenerated line. Annotations whose line is
/// gone (and, without `verbatim`, lines with inline `/* */` notes) are kept as comment lines at the end of the block,
/// so `--write` never deletes hand-written notes.
fn annotate(old: &[&str], new: Vec<String>, verbatim: bool) -> Vec<String> {
    let old_contexts = contexts(old.iter().copied());
    let mut written: Vec<WrittenLine<'_>> = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    for (line, context) in old.iter().zip(old_contexts) {
        let (code, comment) = split_comment(line);
        if code.trim().is_empty() {
            if let Some(c) = comment {
                pending.push(c.trim_end());
            }
            continue;
        }
        written.push(WrittenLine {
            text: line.trim(),
            comment: comment.map(str::trim_end),
            key: line_key(code),
            context,
            leading: std::mem::take(&mut pending),
        });
    }
    let new_contexts = contexts(new.iter().map(String::as_str));
    let keys: Vec<String> = new.iter().map(|l| line_key(l)).collect();
    let mut used = vec![false; written.len()];
    let mut matched: Vec<Option<usize>> = vec![None; new.len()];
    for same_item in [true, false] {
        for (j, key) in keys.iter().enumerate() {
            if matched[j].is_some() {
                continue;
            }
            let found = written.iter().enumerate().position(|(i, w)| {
                !used[i] && w.key == *key && (!same_item || w.context == new_contexts[j])
            });
            if let Some(i) = found {
                used[i] = true;
                matched[j] = Some(i);
            }
        }
    }
    let mut out = Vec::with_capacity(new.len());
    let mut leftovers: Vec<String> = Vec::new();
    for (line, m) in new.into_iter().zip(matched) {
        let Some(i) = m else {
            out.push(line);
            continue;
        };
        let w = &written[i];
        let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
        out.extend(w.leading.iter().map(|c| format!("{indent}{c}")));
        if verbatim {
            out.push(format!("{indent}{}", w.text));
        } else {
            if w.text.contains("/*") {
                leftovers.push(format!("// {}", w.text));
            }
            match w.comment {
                Some(c) => out.push(format!("{line} {c}")),
                None => out.push(line),
            }
        }
    }
    for (w, _) in written.iter().zip(&used).filter(|(_, u)| !**u) {
        out.extend(w.leading.iter().map(|c| c.to_string()));
        if w.annotated() {
            out.push(format!("// {}", w.text));
        }
    }
    out.extend(leftovers);
    out.extend(pending.into_iter().map(str::to_string));
    out
}

/// True when the listing block `block` lists exactly the items of `listing` (by [`diff`]).
fn block_matches(block: &[&str], listing: &ApiListing) -> bool {
    let written = ApiListing {
        krate: listing.krate.clone(),
        items: listing_items(&block.join("\n")).into_iter().collect(),
    };
    diff(
        std::slice::from_ref(&written),
        std::slice::from_ref(listing),
    )
    .is_empty()
}

/// Rewrites the listing blocks of `markdown` from `actual`, keeping all other text; appends a section for a crate
/// that has none.
///
/// A block whose items already match the code (by [`diff`]) is left exactly as written. A block that changes is
/// regenerated, and its annotations are carried over (see `annotate`): unchanged lines stay as written when the block
/// still lists exactly the code's items that way, else the regenerated lines get the `//` comments.
pub fn render(markdown: &str, actual: &[ApiListing]) -> String {
    let nl = if markdown.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let lines: Vec<&str> = markdown.lines().collect();
    let by_name: BTreeMap<&str, &ApiListing> =
        actual.iter().map(|l| (l.krate.as_str(), l)).collect();
    // (first line replaced, one past the last line replaced, new lines)
    let mut edits: Vec<(usize, usize, Vec<String>)> = Vec::new();
    let mut documented = BTreeSet::new();
    for s in sections(&lines) {
        if !documented.insert(s.krate.clone()) {
            continue;
        }
        let Some(listing) = by_name.get(s.krate.as_str()) else {
            continue;
        };
        match s.block {
            Some((open, close)) => {
                let old = &lines[open + 1..close];
                if block_matches(old, listing) {
                    continue; // up to date: keep the block as written
                }
                let kept = annotate(old, block_lines(listing), true);
                let kept_refs: Vec<&str> = kept.iter().map(String::as_str).collect();
                let block = if block_matches(&kept_refs, listing) {
                    kept
                } else {
                    annotate(old, block_lines(listing), false)
                };
                edits.push((open + 1, close, block));
            }
            None => {
                // Before the section's trailing blank lines and `---` separator.
                let mut at = s.end;
                while at > s.heading + 1
                    && (lines[at - 1].trim().is_empty() || lines[at - 1].trim() == "---")
                {
                    at -= 1;
                }
                let mut block = vec![String::new(), "```rust".to_string()];
                block.extend(block_lines(listing));
                block.push("```".to_string());
                edits.push((at, at, block));
            }
        }
    }
    let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    for (start, end, new) in edits {
        out_lines.extend(lines[i..start].iter().map(|l| l.to_string()));
        out_lines.extend(new);
        i = end;
    }
    out_lines.extend(lines[i..].iter().map(|l| l.to_string()));
    for listing in actual.iter().filter(|l| !documented.contains(&l.krate)) {
        if out_lines.last().is_some_and(|l| !l.trim().is_empty()) {
            out_lines.push(String::new());
        }
        out_lines.push("---".to_string());
        out_lines.push(String::new());
        out_lines.push(format!("## {}", listing.krate));
        out_lines.push(String::new());
        out_lines.push("```rust".to_string());
        out_lines.extend(block_lines(listing));
        out_lines.push("```".to_string());
    }
    let mut out = out_lines.join(nl);
    if markdown.ends_with('\n') || markdown.is_empty() {
        out.push_str(nl);
    }
    out
}

/// The directory holding the files of `file`'s child modules (`src/lib.rs` -> `src`, `src/gate.rs` -> `src/gate`).
fn children_dir(file: &Path) -> PathBuf {
    let parent = file.parent().unwrap_or(file);
    match file.file_name().and_then(|n| n.to_str()) {
        Some("lib.rs" | "main.rs" | "mod.rs") => parent.to_path_buf(),
        _ => file.with_extension(""),
    }
}

/// Files and folders of the test modules declared in `trees`, at any inline depth: out-of-line `#[cfg(test)] mod
/// tests;` (its file and its children's folder) and the children's folder of an inline test module (`#[cfg(test)]`, or
/// a body starting with `#![cfg(test)]`). `children` is where the declaring module's child files live; `path_base` is
/// what a `#[path]` attribute is relative to (see [`module_file`]).
fn test_module_paths(trees: &[Tree], children: &Path, path_base: &Path, out: &mut Vec<PathBuf>) {
    for item in parse_items(trees)
        .iter()
        .filter(|i| i.kind == ItemKind::Mod)
    {
        let Some(name) = item.name.as_deref() else {
            continue;
        };
        match item.body() {
            None if item.is_test() => {
                if let Ok((file, dir)) = module_file(children, path_base, name, item) {
                    out.push(file);
                    out.push(dir);
                }
            }
            None => {}
            Some(body) => {
                let dir = children.join(name);
                if item.is_test() || is_test_only(&body.trees) {
                    out.push(dir);
                } else {
                    test_module_paths(&body.trees, &dir, &dir, out);
                }
            }
        }
    }
}

/// Reads the non-test token trees of every `.rs` file under `dirs`, keyed by workspace-relative path. Test code is
/// removed: `#[cfg(test)]` items, fields, arms and statements, modules and files that start with `#![cfg(test)]`
/// (with their child modules' files), and the files of out-of-line test modules.
pub(crate) fn read_sources(
    root: &Path,
    dirs: &[PathBuf],
) -> anyhow::Result<Vec<(String, Vec<Tree>)>> {
    let mut files = Vec::new();
    let mut test_paths = Vec::new();
    for dir in dirs {
        for file in scan::rust_files(dir).with_context(|| format!("listing {}", dir.display()))? {
            let text = std::fs::read_to_string(&file)
                .with_context(|| format!("reading {}", file.display()))?;
            let trees = lex(&text);
            let children = children_dir(&file);
            if is_test_only(&trees) {
                // `mod tests;` whose file starts with `#![cfg(test)]`.
                test_paths.push(file.clone());
                test_paths.push(children);
                continue;
            }
            let base = file.parent().unwrap_or(&file).to_path_buf();
            test_module_paths(&trees, &children, &base, &mut test_paths);
            files.push((file, trees));
        }
    }
    Ok(files
        .into_iter()
        .filter(|(file, _)| !test_paths.iter().any(|t| file.starts_with(t)))
        .map(|(file, trees)| (scan::rel(root, &file), strip_test_code(&trees)))
        .collect())
}

/// The `.set_value(` guard over `ui/cb-ui-editor/src` (no findings while that crate does not exist).
///
/// # Errors
///
/// A source file cannot be read.
pub fn set_value_guard(root: &Path) -> anyhow::Result<Vec<Finding>> {
    let dir = root.join("ui").join("cb-ui-editor").join("src");
    let mut findings = Vec::new();
    for (rel, trees) in read_sources(root, &[dir])? {
        if rel == SET_VALUE_ALLOWED_FILE {
            continue;
        }
        scan::walk(&trees, &mut |seq, i| {
            let call = (seq[i].is(".") || seq[i].is("::"))
                && seq.get(i + 1).is_some_and(|t| t.is_ident("set_value"))
                && seq
                    .get(i + 2)
                    .and_then(|t| t.group_of(Delim::Paren))
                    .is_some();
            if call {
                findings.push(Finding {
                    path: PathBuf::from(&rel),
                    line: seq[i + 1].line(),
                    message: format!(
                        "`.set_value(` clears the editor's undo history; only {SET_VALUE_ALLOWED_FILE} may call it \
                         (DESIGN §3.2)"
                    ),
                });
            }
        });
    }
    Ok(findings)
}

/// The type text after `name :` up to the end of the declaration (`,`, `;`, `=`, `|`, a body, or the sequence end).
fn type_after(seq: &[Tree], start: usize) -> &[Tree] {
    let mut depth = 0usize;
    let mut end = start;
    while end < seq.len() {
        let t = &seq[end];
        if t.is("<") {
            depth += 1;
        } else if t.is(">") {
            depth = depth.saturating_sub(1);
        } else if (depth == 0 && t.is(","))
            || t.is(";")
            || t.is("=")
            || t.is("|")
            || t.group_of(Delim::Brace).is_some()
        {
            break;
        }
        end += 1;
    }
    &seq[start.min(seq.len())..end]
}

/// The `OllamaClient` methods the lifecycle guard watches, with their argument counts (without `self`):
/// `load(model, &LoadOptions, KeepAlive)` and `unload(model, Duration)`.
const WATCHED: &[(&str, usize)] = &[("load", 3), ("unload", 2)];

fn watched_arity(method: &str) -> Option<usize> {
    WATCHED.iter().find(|(m, _)| *m == method).map(|&(_, n)| n)
}

/// Methods that keep what a binding holds: `for c in self.clients.iter()`, `let g = self.gate.clone()`.
const ADAPTERS: &[&str] = &[
    "clone",
    "iter",
    "iter_mut",
    "into_iter",
    "values",
    "values_mut",
    "enumerate",
    "rev",
    "skip",
    "take",
    "filter",
    "as_ref",
    "as_mut",
    "as_deref",
    "borrow",
    "borrow_mut",
    "deref",
    "unwrap",
    "expect",
    "lock",
    "read",
    "write",
    "load",
    "load_full",
    "get",
    "get_mut",
    "first",
    "last",
    "cloned",
    "copied",
    "to_owned",
];

/// True when one of `types` is named anywhere in `trees`.
fn mentions_any(trees: &[Tree], types: &BTreeSet<String>) -> bool {
    flatten(trees)
        .iter()
        .any(|t| t.kind == Kind::Ident && types.contains(&t.text))
}

/// Collects the names declared with one of `types`: `name: Type` (a field, parameter, annotated binding or closure
/// parameter) and functions whose return type names one.
fn collect_typed(seq: &[Tree], types: &BTreeSet<String>, names: &mut BTreeSet<String>) {
    for (i, t) in seq.iter().enumerate() {
        if let Some(g) = t.group() {
            collect_typed(&g.trees, types, names);
            continue;
        }
        if let Some(name) = t.ident()
            && !is_keyword(name)
            && seq.get(i + 1).is_some_and(|n| n.is(":"))
            && mentions_any(type_after(seq, i + 2), types)
        {
            names.insert(name.to_string());
        }
        if t.is_ident("fn")
            && let Some(name) = seq.get(i + 1).and_then(Tree::ident)
        {
            let sig_end = seq[i..]
                .iter()
                .position(|x| x.is(";") || x.group_of(Delim::Brace).is_some())
                .map_or(seq.len(), |p| i + p);
            if let Some(arrow) = seq[i..sig_end].iter().position(|x| x.is("->")) {
                let ret = &seq[i + arrow + 1..sig_end];
                let ret = ret
                    .iter()
                    .position(|x| x.is_ident("where"))
                    .map_or(ret, |w| &ret[..w]);
                if mentions_any(ret, types) {
                    names.insert(name.to_string());
                }
            }
        }
    }
}

/// The names a pattern binds (`c`, `Some(o)`, `(host, client)`, `ref mut x`): lowercase identifiers that are not
/// path segments, field names or keywords.
fn pattern_names(pat: &[Tree]) -> Vec<String> {
    let toks = flatten(pat);
    let mut out = Vec::new();
    for (k, t) in toks.iter().enumerate() {
        if t.kind != Kind::Ident
            || t.text == "_"
            || is_keyword(&t.text)
            || t.text.starts_with(|c: char| c.is_uppercase())
        {
            continue;
        }
        let next = toks.get(k + 1);
        let path_or_field =
            next.is_some_and(|n| n.is("(") || n.is("{") || n.is("::") || n.is(":") || n.is("!"));
        let after_path = k > 0 && toks[k - 1].is("::");
        if !path_or_field && !after_path {
            out.push(t.text.clone());
        }
    }
    out
}

/// `(name, initialiser)` for every binding in `seq`, at any depth: `let PAT = init` (also in `if let` / `while let`)
/// and `for PAT in init`.
fn collect_bindings(seq: &[Tree], out: &mut Vec<(String, Vec<Tree>)>) {
    for (i, t) in seq.iter().enumerate() {
        if let Some(g) = t.group() {
            collect_bindings(&g.trees, out);
            continue;
        }
        let is_let = t.is_ident("let");
        let is_for = t.is_ident("for") && !seq.get(i + 1).is_some_and(|n| n.is("<"));
        if !is_let && !is_for {
            continue;
        }
        let is_sep = |x: &Tree| {
            if is_let { x.is("=") } else { x.is_ident("in") }
        };
        let start = i + 1;
        let Some(sep) = seq[start.min(seq.len())..]
            .iter()
            .position(|x| x.is(";") || x.group_of(Delim::Brace).is_some() || is_sep(x))
            .map(|p| start + p)
        else {
            continue;
        };
        if !is_sep(&seq[sep]) {
            continue;
        }
        // `let x: T = ..`: the pattern ends at the type annotation.
        let pat_end = if is_let {
            seq[start..sep]
                .iter()
                .position(|x| x.is(":"))
                .map_or(sep, |p| start + p)
        } else {
            sep
        };
        let init_start = sep + 1;
        let init_end = seq[init_start.min(seq.len())..]
            .iter()
            .position(|x| x.is(";") || x.is_ident("else") || x.group_of(Delim::Brace).is_some())
            .map_or(seq.len(), |p| init_start + p);
        let init = seq[init_start.min(init_end)..init_end].to_vec();
        for name in pattern_names(&seq[start..pat_end]) {
            out.push((name, init.clone()));
        }
    }
}

/// True when an initialiser yields one of `types`: it names one, or it is (a reference to, an index into, an adapter
/// over, an awaited or `?`-unwrapped) path, field chain or call ending in a known name.
fn init_holds(init: &[Tree], names: &BTreeSet<String>, types: &BTreeSet<String>) -> bool {
    if mentions_any(init, types) {
        return true;
    }
    let mut t = init;
    loop {
        t = match t {
            [first, rest @ ..] if first.is("&") || first.is("*") || first.is_ident("mut") => rest,
            [rest @ .., q] if q.is("?") => rest,
            [rest @ .., dot, aw] if dot.is(".") && aw.is_ident("await") => rest,
            [rest @ .., dot, m, args]
                if dot.is(".")
                    && m.ident().is_some_and(|m| ADAPTERS.contains(&m))
                    && args.group_of(Delim::Paren).is_some() =>
            {
                rest
            }
            [rest @ .., index] if !rest.is_empty() && index.group_of(Delim::Bracket).is_some() => {
                rest
            }
            _ => break,
        };
    }
    if let [only] = t
        && let Some(g) = only.group_of(Delim::Paren)
    {
        return init_holds(&g.trees, names, types);
    }
    // `Arc::clone(&x)`
    if let [.., colons, clone, args] = t
        && colons.is("::")
        && clone.is_ident("clone")
        && let Some(g) = args.group_of(Delim::Paren)
    {
        return init_holds(&g.trees, names, types);
    }
    // A call: the function or method that produced the value (`self.gate()`).
    let t = match t {
        [rest @ .., args] if !rest.is_empty() && args.group_of(Delim::Paren).is_some() => rest,
        _ => t,
    };
    !t.is_empty()
        && t.iter()
            .all(|x| x.ident().is_some() || x.is(".") || x.is("::"))
        && t.last()
            .and_then(Tree::ident)
            .is_some_and(|n| names.contains(n))
}

/// Every name known to hold one of `types`: declared with one, or bound from such a name (to a fixpoint).
fn typed_names(
    files: &[(String, Vec<Tree>)],
    types: &BTreeSet<String>,
    bindings: &[(String, Vec<Tree>)],
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if types.is_empty() {
        return names;
    }
    for (_, trees) in files {
        collect_typed(trees, types, &mut names);
    }
    loop {
        let before = names.len();
        for (name, init) in bindings {
            if !names.contains(name) && init_holds(init, &names, types) {
                names.insert(name.clone());
            }
        }
        if names.len() == before {
            break;
        }
    }
    names.remove("self");
    names
}

/// True when `impl` at `i` starts an impl block (an item), not an `impl Trait` type.
fn starts_impl_block(seq: &[Tree], i: usize) -> bool {
    i == 0
        || seq[i - 1].is(";")
        || seq[i - 1].group_of(Delim::Brace).is_some()
        || seq[i - 1].group_of(Delim::Bracket).is_some()
        || seq[i - 1].is_ident("unsafe")
        || seq[i - 1].is_ident("default")
}

/// The index of the body of the `impl` or `trait` whose keyword is at `i` (its first brace group before any `;`).
fn body_after(seq: &[Tree], i: usize) -> Option<usize> {
    seq[i..]
        .iter()
        .position(|x| x.is(";") || x.group_of(Delim::Brace).is_some())
        .map(|p| i + p)
        .filter(|&k| seq[k].group().is_some())
}

/// True when a trait or impl body declares a watched method (`fn load` / `fn unload`).
fn declares_watched(body: &[Tree]) -> bool {
    body.windows(2)
        .any(|w| w[0].is_ident("fn") && w[1].ident().and_then(watched_arity).is_some())
}

/// Collects the types (other than the client) whose impls declare `load` / `unload`, the traits that declare them,
/// and the traits the client implements.
fn collect_lifecycle_types(
    seq: &[Tree],
    types: &mut BTreeSet<String>,
    traits: &mut BTreeSet<String>,
    client_traits: &mut BTreeSet<String>,
) {
    for (i, t) in seq.iter().enumerate() {
        if t.is_ident("impl")
            && starts_impl_block(seq, i)
            && let Some(k) = body_after(seq, i)
        {
            let header = ImplHeader::parse(&seq[i..k]);
            let base = type_base_name(&header.self_ty);
            if base.as_deref() == Some(CLIENT) {
                if let Some(tr) = header.trait_path.as_deref().and_then(type_base_name) {
                    client_traits.insert(tr);
                }
            } else if let Some(b) = base
                && seq[k].group().is_some_and(|g| declares_watched(&g.trees))
            {
                types.insert(b);
            }
        }
        if t.is_ident("trait")
            && let Some(name) = seq.get(i + 1).and_then(Tree::ident)
            && let Some(k) = body_after(seq, i)
            && seq[k].group().is_some_and(|g| declares_watched(&g.trees))
        {
            traits.insert(name.to_string());
        }
        if let Some(g) = t.group() {
            collect_lifecycle_types(&g.trees, types, traits, client_traits);
        }
    }
}

/// What the lifecycle guard knows about the scanned sources (see the module docs).
struct Known {
    /// Names declared with the client type, or bound from one.
    clients: BTreeSet<String>,
    /// Types and traits other than the client that declare their own `load` / `unload` (cb-llm's `ModelGate`).
    other_types: BTreeSet<String>,
    /// Names declared with one of `other_types`, or bound from one.
    others: BTreeSet<String>,
}

impl Known {
    fn of(files: &[(String, Vec<Tree>)]) -> Self {
        let mut types = BTreeSet::new();
        let mut traits = BTreeSet::new();
        let mut client_traits = BTreeSet::new();
        let mut bindings = Vec::new();
        for (_, trees) in files {
            collect_lifecycle_types(trees, &mut types, &mut traits, &mut client_traits);
            collect_bindings(trees, &mut bindings);
        }
        let mut other_types = types;
        other_types.extend(traits.into_iter().filter(|t| !client_traits.contains(t)));
        other_types.remove(CLIENT);
        let clients = typed_names(files, &BTreeSet::from([CLIENT.to_string()]), &bindings);
        let others = typed_names(files, &other_types, &bindings);
        Self {
            clients,
            other_types,
            others,
        }
    }

    /// True when the name is known to hold another lifecycle type and never a client.
    fn is_other(&self, name: &str) -> bool {
        self.others.contains(name) && !self.clients.contains(name)
    }
}

/// What `self` is inside the impl or trait being scanned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SelfKind {
    /// `impl OllamaClient`.
    Client,
    /// The impl of, or a trait among, [`Known::other_types`].
    Other,
    /// Anything else, or outside any impl.
    Unknown,
}

/// A method call's receiver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Receiver<'a> {
    /// `self.unload(..)`.
    SelfValue,
    /// The name the receiver ends in: `a.b.c.load(` -> `c`, `self.client()?.load(` -> `client`,
    /// `self.clients[0].load(` -> `clients`.
    Name(&'a str),
    /// Anything else: a tuple field (`self.0`), a parenthesized expression, a literal.
    Unknown,
}

fn receiver(seq: &[Tree], dot: usize) -> Receiver<'_> {
    let Some(mut k) = dot.checked_sub(1) else {
        return Receiver::Unknown;
    };
    loop {
        if seq[k].is("?") && k >= 1 {
            k -= 1;
        } else if seq[k].is_ident("await") && k >= 2 && seq[k - 1].is(".") {
            k -= 2;
        } else {
            break;
        }
    }
    let name = match &seq[k] {
        Tree::Group(g) if g.delim != Delim::Brace => k.checked_sub(1).and_then(|p| seq[p].ident()),
        t => t.ident(),
    };
    match name {
        Some("self") => Receiver::SelfValue,
        Some(n) if !is_keyword(n) => Receiver::Name(n),
        _ => Receiver::Unknown,
    }
}

/// The number of top-level arguments in a call's argument trees; the commas of closure parameters (`|a, b|`) and of
/// turbofish generics (`f::<A, B>()`) do not count.
fn arg_count(args: &[Tree]) -> usize {
    let mut count = 0;
    let mut in_arg = false;
    let mut i = 0;
    while i < args.len() {
        if !in_arg {
            in_arg = true;
            count += 1;
            let mut j = i;
            while args
                .get(j)
                .is_some_and(|x| x.is_ident("move") || x.is_ident("async"))
            {
                j += 1;
            }
            if args.get(j).is_some_and(|x| x.is("|"))
                && let Some(close) = args[j + 1..].iter().position(|x| x.is("|"))
            {
                i = j + 1 + close + 1;
                continue;
            }
        }
        let t = &args[i];
        if t.is("::") && args.get(i + 1).is_some_and(|x| x.is("<")) {
            let mut depth = 0usize;
            let mut k = i + 1;
            while k < args.len() {
                if args[k].is("<") {
                    depth += 1;
                } else if args[k].is(">") {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                k += 1;
            }
            i = k + 1;
            continue;
        }
        if t.is(",") {
            in_arg = false;
        }
        i += 1;
    }
    count
}

/// True for a watched method call whose receiver is known to be another lifecycle type.
fn method_exempt(seq: &[Tree], dot: usize, known: &Known, self_kind: SelfKind) -> bool {
    match receiver(seq, dot) {
        Receiver::SelfValue => self_kind == SelfKind::Other,
        Receiver::Name(n) => known.is_other(n),
        Receiver::Unknown => false,
    }
}

/// Whether the path call `Ty::load(..)` / `Ty::unload(..)` (its `::` at `colons`, `arity` arguments) is a finding:
/// the client's (any arguments), `Self`'s inside the client's impl, or an unknown type's with the client's arity plus
/// the receiver (an alias such as `use OllamaClient as Ollama`). Module paths (`metadata::load(root)`) and the other
/// lifecycle types are not.
fn path_call_flagged(
    seq: &[Tree],
    colons: usize,
    method: &str,
    arity: usize,
    known: &Known,
    self_kind: SelfKind,
) -> bool {
    let Some(expected) = watched_arity(method).map(|n| n + 1) else {
        return false;
    };
    let Some(prev) = colons.checked_sub(1).map(|p| &seq[p]) else {
        return false;
    };
    let ty = match prev.ident() {
        Some(name) => Some(name.to_string()),
        // `<T>::unload` / `<T as Trait>::unload`: the qualified self type.
        None if prev.is(">") => seq[..colons - 1]
            .iter()
            .rposition(|x| x.is("<"))
            .and_then(|o| type_base_name(&seq[o + 1..colons - 1])),
        None => None,
    };
    match ty.as_deref() {
        Some(CLIENT) => true,
        Some("Self") => match self_kind {
            SelfKind::Client => true,
            SelfKind::Other => false,
            SelfKind::Unknown => arity == expected,
        },
        Some(t) if known.other_types.contains(t) => false,
        Some(t) if t.starts_with(|c: char| c.is_uppercase()) => arity == expected,
        _ => false,
    }
}

/// Watched `load` / `unload` calls in `seq` (see the module docs): `(line, method)`.
fn lifecycle_calls(
    seq: &[Tree],
    known: &Known,
    self_kind: SelfKind,
    out: &mut Vec<(usize, String)>,
) {
    let mut i = 0;
    while i < seq.len() {
        let t = &seq[i];
        if (t.is(".") || t.is("::"))
            && let Some(m) = seq
                .get(i + 1)
                .and_then(Tree::ident)
                .filter(|m| watched_arity(m).is_some())
            && let Some(args) = seq.get(i + 2).and_then(|g| g.group_of(Delim::Paren))
        {
            let arity = arg_count(&args.trees);
            let flagged = if t.is(".") {
                Some(arity) == watched_arity(m) && !method_exempt(seq, i, known, self_kind)
            } else {
                path_call_flagged(seq, i, m, arity, known, self_kind)
            };
            if flagged {
                out.push((seq[i + 1].line(), m.to_string()));
            }
        }
        let is_impl = t.is_ident("impl") && starts_impl_block(seq, i);
        let is_trait = t.is_ident("trait") && seq.get(i + 1).and_then(Tree::ident).is_some();
        if (is_impl || is_trait)
            && let Some(k) = body_after(seq, i)
        {
            let name = if is_impl {
                type_base_name(&ImplHeader::parse(&seq[i..k]).self_ty)
            } else {
                seq.get(i + 1).and_then(Tree::ident).map(str::to_string)
            };
            let kind = match name.as_deref() {
                Some(CLIENT) if is_impl => SelfKind::Client,
                Some(n) if known.other_types.contains(n) => SelfKind::Other,
                _ => SelfKind::Unknown,
            };
            if let Some(g) = seq[k].group() {
                lifecycle_calls(&g.trees, known, kind, out);
            }
            i = k + 1;
            continue;
        }
        if let Some(g) = t.group() {
            lifecycle_calls(&g.trees, known, self_kind, out);
        }
        i += 1;
    }
}

/// The lifecycle guard over every crate's non-test sources.
///
/// # Errors
///
/// A source file cannot be read.
pub fn lifecycle_guard(root: &Path) -> anyhow::Result<Vec<Finding>> {
    let dirs = scan::src_dirs(
        root,
        &["crates", "tools", "ui", "app", "xtask"],
        crate::dag::DEV_ONLY,
    )
    .with_context(|| format!("listing the packages of {}", root.display()))?;
    let files = read_sources(root, &dirs)?;
    let known = Known::of(&files);
    let mut findings = Vec::new();
    for (rel, trees) in &files {
        if rel == LIFECYCLE_GATE_FILE {
            continue;
        }
        let mut calls = Vec::new();
        lifecycle_calls(trees, &known, SelfKind::Unknown, &mut calls);
        for (line, method) in calls {
            let shape = if method == "load" {
                "`.load(model, options, keep_alive)`"
            } else {
                "`.unload(model, timeout)`"
            };
            findings.push(Finding {
                path: PathBuf::from(rel),
                line,
                message: format!(
                    "`OllamaClient::{method}` outside {LIFECYCLE_GATE_FILE}: every unload and every possibly-loading \
                     request goes through cb-llm's lifecycle gate (DESIGN §7.4). Matched by call shape ({shape}); if \
                     the receiver is another type, declare it with that type (a field, parameter or annotated \
                     binding) and give the type its own `{method}`"
                ),
            });
        }
    }
    Ok(findings)
}

fn print_diff(d: &ApiDiff, documented: bool) {
    if !documented {
        eprintln!(
            "  {}: no listing in {CONTRACTS_FILE} ({} public items)",
            d.krate,
            d.added.len()
        );
        return;
    }
    eprintln!(
        "  {}: {} item(s) not in {CONTRACTS_FILE}, {} item(s) no longer in the code",
        d.krate,
        d.added.len(),
        d.removed.len()
    );
    for item in &d.added {
        eprintln!("    + {item}");
    }
    for item in &d.removed {
        eprintln!("    - {item}");
    }
}

/// `cargo xtask check-contracts`: the API diff and both guards; prints every difference and finding and returns
/// whether there were none.
///
/// # Errors
///
/// A source file or the contracts file cannot be read.
pub fn check(root: &Path) -> anyhow::Result<bool> {
    let actual = workspace_listings(root)?;
    let path = root.join(CONTRACTS_FILE);
    let markdown =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let documented = parse_contracts(&markdown);
    let diffs = diff(&documented, &actual);
    let mut findings = set_value_guard(root)?;
    findings.extend(lifecycle_guard(root)?);

    if !diffs.is_empty() {
        eprintln!(
            "check-contracts: the public API differs from {CONTRACTS_FILE} for {} crate(s):",
            diffs.len()
        );
        for d in &diffs {
            print_diff(d, documented.iter().any(|l| l.krate == d.krate));
        }
        eprintln!(
            "  A breaking change needs a contract-change request (and, for cb-api, a FakeCore update); once it is \
             agreed, `cargo xtask contracts --write` regenerates the listings and keeps the prose around them."
        );
    }
    if !findings.is_empty() {
        eprintln!(
            "check-contracts: {} forbidden call site(s):",
            findings.len()
        );
        for f in &findings {
            eprintln!("  {f}");
        }
    }
    let ok = diffs.is_empty() && findings.is_empty();
    if ok {
        println!(
            "check-contracts: ok ({} crates match {CONTRACTS_FILE}; no forbidden set_value, load or unload calls)",
            actual.len()
        );
    }
    Ok(ok)
}

/// `cargo xtask contracts [--write]`: prints the generated listings, or (with `write`) rewrites [`CONTRACTS_FILE`].
///
/// # Errors
///
/// A source file or the contracts file cannot be read or written.
pub fn generate(root: &Path, write: bool) -> anyhow::Result<()> {
    let actual = workspace_listings(root)?;
    if !write {
        for listing in &actual {
            println!(
                "## {}\n\n```rust\n{}```\n",
                listing.krate,
                render_listing(&listing.items)
            );
        }
        return Ok(());
    }
    let path = root.join(CONTRACTS_FILE);
    let markdown =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let updated = render(&markdown, &actual);
    if updated == markdown {
        println!("contracts: {CONTRACTS_FILE} is up to date");
        return Ok(());
    }
    std::fs::write(&path, &updated).with_context(|| format!("writing {}", path.display()))?;
    let changed: Vec<String> = diff(&parse_contracts(&markdown), &actual)
        .into_iter()
        .map(|d| d.krate)
        .collect();
    println!(
        "contracts: rewrote the listings in {CONTRACTS_FILE} ({} crate(s) changed: {})",
        changed.len(),
        changed.join(", ")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::TempTree;

    fn listing(krate: &str, items: &[&str]) -> ApiListing {
        let mut items: Vec<String> = items.iter().map(|s| s.to_string()).collect();
        items.sort();
        ApiListing {
            krate: krate.to_string(),
            items,
        }
    }

    const MD: &str = "# Contracts\n\nIntro.\n\n---\n\n## cb-a (notes)\n\nProse about cb-a.\n\n```rust\npub fn a(); // comment\npub mod m {\n    pub struct S;\n}\n```\n\nAfter the block.\n\n---\n\n## cb-b\n\nNo block yet.\n\n---\n\n## Not a crate\n\n```rust\npub fn ignored();\n```\n";

    #[test]
    fn parses_sections_and_blocks() {
        let parsed = parse_contracts(MD);
        assert_eq!(
            parsed,
            [listing(
                "cb-a",
                &["pub fn a();", "pub mod m;", "[m] pub struct S;"]
            )]
        );
        assert_eq!(
            crate_heading("## `cb-api` (complete)"),
            Some("cb-api".to_string())
        );
        assert_eq!(crate_heading("## Notes and open questions"), None);
        assert_eq!(crate_heading("### cb-x"), None);
    }

    #[test]
    fn diff_reports_both_directions_and_missing_crates() {
        let doc = [
            listing("cb-a", &["pub fn a();", "pub fn old();"]),
            listing("gone", &["pub fn g();"]),
        ];
        let act = [
            listing("cb-a", &["pub fn a();", "pub fn new();"]),
            listing("cb-b", &["pub fn b();"]),
            listing("cb-c", &[]),
        ];
        let d = diff(&doc, &act);
        assert_eq!(
            d,
            [
                ApiDiff {
                    krate: "cb-a".into(),
                    added: vec!["pub fn new();".into()],
                    removed: vec!["pub fn old();".into()],
                },
                ApiDiff {
                    krate: "cb-b".into(),
                    added: vec!["pub fn b();".into()],
                    removed: vec![],
                },
                ApiDiff {
                    krate: "gone".into(),
                    added: vec![],
                    removed: vec!["pub fn g();".into()],
                },
            ]
        );
        assert!(diff(&act, &act).is_empty());
    }

    #[test]
    fn diff_ignores_path_spelling_and_mut_bindings() {
        let doc = [listing(
            "cb-a",
            &[
                "impl Display for CoreError {}",
                "pub struct Handle { .. }",
                "[m] impl ChatRequest { pub fn format(self, schema: Value) -> Self; }",
                "pub fn f(x: &mut Vec<u8>) -> tokio::sync::watch::Receiver<u8>;",
                "pub use cb_types::Thing;",
            ],
        )];
        let act = [listing(
            "cb-a",
            &[
                "impl fmt::Display for CoreError {}",
                "pub struct Handle { .. }",
                "[m] impl ChatRequest { pub fn format(mut self, schema: serde_json::Value) -> Self; }",
                "pub fn f(x: &mut Vec<u8>) -> watch::Receiver<u8>;",
                "pub use types::Thing;",
            ],
        )];
        assert_eq!(
            diff(&doc, &act),
            [ApiDiff {
                krate: "cb-a".into(),
                added: vec!["pub use types::Thing;".into()],
                removed: vec!["pub use cb_types::Thing;".into()],
            }]
        );
        // `&mut` and `<T as Trait>::X` are left alone.
        assert_eq!(
            comparison_key("pub fn f(a: u8, mut b: &mut T);"),
            "pub fn f(a: u8, b: &mut T);"
        );
        assert_eq!(
            comparison_key("[x::y] pub fn g() -> <T as ::core::ops::Add>::Output;"),
            "[x::y] pub fn g() -> <T as Add>::Output;"
        );
        // Hand-written `{ /* private */ }` reads like generated `{ .. }`.
        assert_eq!(
            listing_items("pub struct S { /* private */ }")
                .into_iter()
                .collect::<Vec<_>>(),
            ["pub struct S { .. }"]
        );
    }

    #[test]
    fn render_rewrites_blocks_and_keeps_prose() {
        let act = [
            listing("cb-a", &["pub fn a();", "pub fn a2(x: u32) -> u32;"]),
            listing("cb-b", &["pub struct B;"]),
            listing("cb-new", &["pub fn n();"]),
        ];
        let out = render(MD, &act);
        // The changed cb-a block is regenerated; its annotation stays on its line.
        assert!(out.starts_with("# Contracts\n\nIntro.\n\n---\n\n## cb-a (notes)\n\nProse about cb-a.\n\n```rust\npub fn a(); // comment\npub fn a2(x: u32) -> u32;\n```\n\nAfter the block.\n"), "{out}");
        assert!(
            out.contains("## cb-b\n\nNo block yet.\n\n```rust\npub struct B;\n```\n\n---\n"),
            "{out}"
        );
        assert!(
            out.contains("## Not a crate\n\n```rust\npub fn ignored();\n```\n"),
            "{out}"
        );
        assert!(
            out.ends_with("\n---\n\n## cb-new\n\n```rust\npub fn n();\n```\n"),
            "{out}"
        );
        // Rendering is idempotent and the result parses back to the code.
        assert_eq!(render(&out, &act), out);
        assert!(diff(&parse_contracts(&out), &act).is_empty());
        // CRLF files stay CRLF.
        let crlf = MD.replace('\n', "\r\n");
        let out_crlf = render(&crlf, &act);
        assert!(!out_crlf.replace("\r\n", "").contains('\n'));
        assert_eq!(out_crlf.replace("\r\n", "\n"), out);
    }

    #[test]
    fn render_keeps_up_to_date_blocks_and_carries_annotations() {
        // Up to date (spelling differences included): the block is left exactly as written.
        let md = "## cb-a\n\n```rust\n// Hand-written note.\npub fn a() -> fmt::Result;   // frozen\nimpl Display for A {}\n```\n";
        let act = [listing(
            "cb-a",
            &["impl std::fmt::Display for A {}", "pub fn a() -> Result;"],
        )];
        assert_eq!(render(md, &act), md);
        // Changed: annotations follow their lines, and an unchanged line keeps its hand alignment (it is copied as
        // written); one whose line is gone is kept at the end of the block.
        let md = "## cb-a\n\n```rust\n// About a.\npub fn a();   // frozen\npub fn gone(); // was here\npub mod m {\n    pub fn b(); // in m\n}\n// trailing note\n```\n";
        let act = [listing(
            "cb-a",
            &[
                "pub fn a();",
                "pub fn new();",
                "pub mod m;",
                "[m] pub fn b();",
            ],
        )];
        let out = render(md, &act);
        assert_eq!(
            out,
            "## cb-a\n\n```rust\n// About a.\npub fn a();   // frozen\npub fn new();\npub mod m {\n    pub fn b(); // in m\n}\n// pub fn gone(); // was here\n// trailing note\n```\n"
        );
        // An unchanged line's inline `/* */` note survives a rewrite of its block.
        let md = "## cb-a\n\n```rust\npub struct S { /* x */ }   // opaque\n```\n";
        let act = [listing("cb-a", &["pub struct S { .. }", "pub fn new();"])];
        let out = render(md, &act);
        assert_eq!(
            out,
            "## cb-a\n\n```rust\npub fn new();\npub struct S { /* x */ }   // opaque\n```\n"
        );
        assert!(diff(&parse_contracts(&out), &act).is_empty(), "{out}");
        assert_eq!(render(&out, &act), out);
        // Idempotent, and the annotated listing still parses to the code.
        assert_eq!(render(&out, &act), out);
        assert!(diff(&parse_contracts(&out), &act).is_empty());
        assert_eq!(
            split_comment(r#"pub const X: &str = "a // b"; // c"#),
            (r#"pub const X: &str = "a // b"; "#, Some("// c"))
        );
    }

    #[test]
    fn diff_matches_same_keyed_items_by_spelling() {
        // Two `From<..Error>` impls share a comparison key; each matches its own spelling.
        let doc = [listing(
            "cb-a",
            &[
                "impl From<io::Error> for E {}",
                "impl From<rusqlite::Error> for E {}",
            ],
        )];
        let act = [listing(
            "cb-a",
            &[
                "impl From<std::io::Error> for E {}",
                "impl From<serde_json::Error> for E {}",
            ],
        )];
        assert_eq!(
            diff(&doc, &act),
            [ApiDiff {
                krate: "cb-a".into(),
                added: vec!["impl From<serde_json::Error> for E {}".into()],
                removed: vec!["impl From<rusqlite::Error> for E {}".into()],
            }]
        );
    }

    #[test]
    fn extract_reads_the_package_name() {
        let t = TempTree::new(
            "contracts",
            &[
                (
                    "Cargo.toml",
                    "[package]\nname = \"cb-demo\"\nversion.workspace = true\n\n[dependencies]\nname = \"x\"\n",
                ),
                ("src/lib.rs", "pub fn demo() {}\n"),
            ],
        );
        let l = extract(&t.0).unwrap();
        assert_eq!(l, listing("cb-demo", &["pub fn demo();"]));
    }

    #[test]
    fn set_value_guard_allows_only_the_load_file() {
        let t = TempTree::new(
            "contracts",
            &[
                (
                    "ui/cb-ui-editor/src/essay/load.rs",
                    "fn load(s: &mut S) { s.set_value(text, window, cx); }",
                ),
                (
                    "ui/cb-ui-editor/src/essay/mod.rs",
                    "fn edit(s: &mut S) {\n    s.insert(x);\n    s.set_value(t, w, cx);\n}\n// s.set_value(in a comment)\nconst X: &str = \".set_value(\";\n#[cfg(test)]\nmod tests { fn t() { s.set_value(a) } }\n",
                ),
            ],
        );
        let f = set_value_guard(&t.0).unwrap();
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].path, PathBuf::from("ui/cb-ui-editor/src/essay/mod.rs"));
        assert_eq!(f[0].line, 3);
        let none = TempTree::new("contracts", &[("crates/a/src/lib.rs", "")]);
        assert!(set_value_guard(&none.0).unwrap().is_empty());
    }

    #[test]
    fn lifecycle_guard_finds_client_calls_outside_the_gate() {
        let t = TempTree::new(
            "contracts",
            &[
                (
                    "crates/cb-ollama/src/client.rs",
                    "pub struct OllamaClient { inner: Arc<Inner> }\nimpl OllamaClient {\n    pub async fn load(&self) {}\n    pub async fn warm(&self) { self.load(m, l, k).await; }\n    fn base(&self) { self.inner.base_url.load(); }\n}\n",
                ),
                (
                    "crates/cb-llm/src/gate.rs",
                    "pub struct ModelGate { client: OllamaClient }\nimpl ModelGate { pub async fn unload(&self, m: &str, p: Purpose) { self.client.unload(m, T).await; } }\n",
                ),
                (
                    "crates/cb-llm/src/scheduler.rs",
                    "struct S { gate: ModelGate, ollama: OllamaClient, flag: AtomicBool }\nimpl S {\n    async fn quit(&self) {\n        self.gate.unload(m, Purpose::Quit).await;\n        self.flag.load(Ordering::Acquire);\n        let c = self.ollama.clone();\n        c.unload(m, t).await?;\n        self.client_ref().load(m, &o, k).await;\n        OllamaClient::unload(&c, m, t).await;\n    }\n    fn client_ref(&self) -> &OllamaClient { &self.ollama }\n}\n#[cfg(test)]\nmod tests { fn t(c: OllamaClient) { c.unload(m, t); } }\n",
                ),
                (
                    "crates/cb-core/src/lib.rs",
                    "fn f(store: Store, http: OllamaClient) { store.load(id); let x = http; x.load(a, b, c); }\nfn g(x: impl Fn()) -> impl Future<Output = ()> { async {} }\n",
                ),
                (
                    "crates/cb-testkit/src/lib.rs",
                    "fn helper(c: OllamaClient) { c.unload(m, t); }",
                ),
                (
                    "crates/cb-store/src/lib.rs",
                    "mod inner { #[cfg(test)] mod checks; }\n#[cfg(test)]\nmod tests;\n",
                ),
                (
                    "crates/cb-store/src/tests.rs",
                    "fn t(c: OllamaClient) { c.unload(m, t); }",
                ),
                (
                    "crates/cb-store/src/tests/more.rs",
                    "fn t(c: OllamaClient) { c.load(m, t); }",
                ),
                (
                    "crates/cb-store/src/inner/checks.rs",
                    "fn t(c: OllamaClient) { c.load(m, t); }",
                ),
                (
                    "crates/cb-llm/tests/live.rs",
                    "fn t(c: OllamaClient) { c.unload(m, t); }",
                ),
            ],
        );
        let f = lifecycle_guard(&t.0).unwrap();
        let got: Vec<(String, usize, bool)> = f
            .iter()
            .map(|f| {
                (
                    scan::rel(Path::new(""), &f.path),
                    f.line,
                    f.message.starts_with("`OllamaClient::unload`"),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("crates/cb-core/src/lib.rs".to_string(), 1, false),
                ("crates/cb-llm/src/scheduler.rs".to_string(), 7, true),
                ("crates/cb-llm/src/scheduler.rs".to_string(), 8, false),
                ("crates/cb-llm/src/scheduler.rs".to_string(), 9, true),
                ("crates/cb-ollama/src/client.rs".to_string(), 4, false),
            ]
        );
    }

    /// Findings for `crates/cb-core/src/lib.rs` = `src`, with the gate (`ModelGate` has its own `unload`) present.
    fn core_findings(src: &str) -> Vec<usize> {
        let t = TempTree::new(
            "contracts",
            &[
                (
                    "crates/cb-llm/src/gate.rs",
                    "pub struct ModelGate { client: OllamaClient }\nimpl ModelGate {\n    pub async fn unload(&self, m: &str, p: Purpose) -> UnloadOutcome { self.client.unload(m, T).await }\n}\n",
                ),
                ("crates/cb-core/src/lib.rs", src),
            ],
        );
        lifecycle_guard(&t.0)
            .unwrap()
            .into_iter()
            .map(|f| f.line)
            .collect()
    }

    #[test]
    fn lifecycle_guard_goes_by_call_shape() {
        // Caught whatever the receiver: indexed, loop-bound, `if let`-bound, aliased, tuple field, after a
        // `#[cfg(test)]` field or match arm, a turbofish argument, an alias path call.
        let src = r#"use cb_ollama::OllamaClient as Ollama;
pub struct Pool { #[cfg(test)] pub calls: Vec<u8>, clients: Vec<OllamaClient>, maybe: Option<OllamaClient> }
pub struct Ours(Ollama);
impl Pool {
    async fn a(&self) { self.clients[0].unload(m, T).await; }
    async fn b(&self) { for c in &self.clients { c.unload(m, T).await; } }
    async fn c(&self) { if let Some(o) = &self.maybe { o.unload(m, T).await; } }
    async fn d(&self, cmd: Cmd) { match cmd { #[cfg(test)] Cmd::P => p(), Cmd::Q => x.load(m, &o, k).await } }
    async fn e(&self, o: &Ollama) { o.load(m, &Opts::<A, B>::new(), |a, b| a + b).await; }
    async fn f(&self) { Ollama::unload(&c, m, T).await; }
}
impl Ours { async fn g(&self) { self.0.unload(m, T).await; } }
"#;
        assert_eq!(core_findings(src), [5, 6, 7, 8, 9, 10, 12]);
        // Not caught: other arities (atomics, ArcSwap, a store's one-argument `load`), another lifecycle type's
        // calls (through a field, a binding, a getter, `self` in its impl, a path), module paths, test code.
        let src = r#"pub struct Core { gate: Arc<ModelGate>, ollama: arc_swap::ArcSwap<OllamaClient>, stop: AtomicBool }
impl Core {
    fn gate(&self) -> &ModelGate { &self.gate }
    async fn quit(&self) {
        self.stop.load(Ordering::Acquire);
        let current = (**self.ollama.load()).clone();
        store.load(id);
        self.gate.unload(m, Purpose::Quit).await;
        let g = self.gate.clone();
        g.unload(m, Purpose::Quit).await;
        self.gate().unload(m, Purpose::Quit).await;
        ModelGate::unload(&self.gate, m, Purpose::Quit).await;
        let meta = metadata::load(root, a, b, c);
    }
}
pub struct Wrapper { gate: ModelGate }
impl Wrapper { async fn unload(&self, m: &str, p: Purpose) { self.gate.unload(m, p).await } async fn q(&self) { self.unload(m, p).await; Self::unload(self, m, p).await; } }
#[cfg(test)]
mod tests { fn t(c: OllamaClient) { c.unload(m, t); } }
"#;
        assert_eq!(core_findings(src), Vec::<usize>::new());
        // A name declared both ways is not exempt.
        let src = "struct A { gate: ModelGate }\nstruct B { gate: OllamaClient }\nfn f(b: B) { b.gate.unload(m, t); }\n";
        assert_eq!(core_findings(src), [3]);
    }

    #[test]
    fn test_only_modules_are_not_scanned() {
        let t = TempTree::new(
            "contracts",
            &[
                (
                    "crates/cb-llm/src/lib.rs",
                    "mod tests;\nmod inline { #![cfg(test)] fn h(c: OllamaClient) { c.unload(m, t); } }\n#[cfg(test)]\nmod more { mod deep; }\n",
                ),
                (
                    "crates/cb-llm/src/tests.rs",
                    "#![cfg(test)]\nmod nested;\nfn helper(c: OllamaClient) { c.unload(m, t); }\n",
                ),
                (
                    "crates/cb-llm/src/tests/nested.rs",
                    "fn n(c: OllamaClient) { c.unload(m, t); }\n",
                ),
                (
                    "crates/cb-llm/src/more/deep.rs",
                    "fn n(c: OllamaClient) { c.unload(m, t); }\n",
                ),
                (
                    "crates/cb-llm/src/real.rs",
                    "fn r(c: OllamaClient) { c.unload(m, t); }\n",
                ),
            ],
        );
        let f = lifecycle_guard(&t.0).unwrap();
        let paths: Vec<String> = f
            .iter()
            .map(|f| scan::rel(Path::new(""), &f.path))
            .collect();
        assert_eq!(paths, ["crates/cb-llm/src/real.rs"]);
    }

    #[test]
    fn argument_counts() {
        let count = |src: &str| {
            let t = lex(src);
            arg_count(&t[0].group().unwrap().trees)
        };
        assert_eq!(count("()"), 0);
        assert_eq!(count("(a)"), 1);
        assert_eq!(count("(a, b,)"), 2);
        assert_eq!(count("(|a, b| a + b, move || x, async |y| y)"), 3);
        assert_eq!(count("(f::<A, B>(x), HashMap::<K, V>::new(), z)"), 3);
        assert_eq!(count("(a | b, c)"), 2);
    }

    #[test]
    fn the_workspace_api_round_trips_through_a_listing() {
        // Every real crate's API, rendered and parsed back, is unchanged (exercises real-world syntax).
        let root = crate::workspace_root();
        let mut checked = 0;
        for dir in scan::src_dirs(&root, &["crates", "tools", "xtask"], &[]).unwrap() {
            let krate = dir.parent().unwrap();
            if !krate.join("src/lib.rs").is_file() {
                continue;
            }
            let l = extract(krate).unwrap();
            let rendered = render_listing(&l.items);
            let back: Vec<String> = listing_items(&rendered).into_iter().collect();
            assert_eq!(back, l.items, "{}:\n{rendered}", l.krate);
            checked += 1;
        }
        assert!(checked >= 20, "{checked}");
    }
}
