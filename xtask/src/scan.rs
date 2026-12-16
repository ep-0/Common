//! Finding the workspace's Rust sources for the call-site guards, and walking their token trees.

use std::io;
use std::path::{Path, PathBuf};

use crate::lex::Tree;

/// Every `.rs` file under `dir`, sorted; a missing directory has none.
///
/// # Errors
///
/// A directory cannot be listed.
pub(crate) fn rust_files(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    if !dir.is_dir() {
        return Ok(out);
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                stack.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The `src` directories of the packages in `root/<group>` (a package itself, like `xtask`) or `root/<group>/*`
/// (like `crates`), sorted; packages whose directory name is in `exclude` are skipped.
///
/// # Errors
///
/// A directory cannot be listed.
pub(crate) fn src_dirs(root: &Path, groups: &[&str], exclude: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for group in groups {
        let dir = root.join(group);
        if dir.join("Cargo.toml").is_file() {
            out.push(dir.join("src"));
            continue;
        }
        if !dir.is_dir() {
            continue;
        }
        let mut packages = Vec::new();
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if entry.file_type()?.is_dir()
                && !exclude.contains(&name.as_str())
                && entry.path().join("src").is_dir()
            {
                packages.push(entry.path().join("src"));
            }
        }
        packages.sort();
        out.extend(packages);
    }
    Ok(out)
}

/// `path` relative to `root`, with `/` separators (how DESIGN and the guards name files).
pub(crate) fn rel(root: &Path, path: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Calls `f(sequence, index)` for every position of every token sequence in `trees` (the top level and the inside of
/// every group, depth first).
pub(crate) fn walk(trees: &[Tree], f: &mut impl FnMut(&[Tree], usize)) {
    for i in 0..trees.len() {
        f(trees, i);
        if let Some(g) = trees[i].group() {
            walk(&g.trees, f);
        }
    }
}

/// A fresh empty directory under the system temp directory (tests only; the caller removes it).
#[cfg(test)]
pub(crate) fn temp_dir(tag: &str) -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "cb-xtask-{tag}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A temp directory removed on drop, with files written from `(relative path, content)` pairs (tests only).
#[cfg(test)]
pub(crate) struct TempTree(pub(crate) PathBuf);

#[cfg(test)]
impl TempTree {
    pub(crate) fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let dir = temp_dir(tag);
        for (rel, content) in files {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, content).unwrap();
        }
        Self(dir)
    }
}

#[cfg(test)]
impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sources_and_packages() {
        let t = TempTree::new(
            "scan",
            &[
                ("crates/a/src/lib.rs", ""),
                ("crates/a/src/m/x.rs", ""),
                ("crates/a/src/notes.txt", ""),
                ("crates/skip/src/lib.rs", ""),
                ("crates/nosrc/Cargo.toml", ""),
                ("xtask/Cargo.toml", ""),
                ("xtask/src/main.rs", ""),
            ],
        );
        let dirs = src_dirs(&t.0, &["crates", "xtask", "ui"], &["skip"]).unwrap();
        let rels: Vec<String> = dirs.iter().map(|d| rel(&t.0, d)).collect();
        assert_eq!(rels, ["crates/a/src", "xtask/src"]);
        let files: Vec<String> = rust_files(&dirs[0])
            .unwrap()
            .iter()
            .map(|f| rel(&t.0, f))
            .collect();
        assert_eq!(files, ["crates/a/src/lib.rs", "crates/a/src/m/x.rs"]);
        assert!(rust_files(&t.0.join("missing")).unwrap().is_empty());
    }
}
