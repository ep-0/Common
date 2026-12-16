//! `unified_diff` output parses with gpui-component's `DiffFile::parse` (§13 acceptance).
//!
//! gpui must not be a dependency of this crate, so this test carries a port of the checks that gpui-component
//! 1.0's `DiffFile::parse` (`src/diff/parser.rs`, default `DiffParseOptions`) applies to a unified diff without Git
//! headers: file headers (`--- ` followed by `+++ `), hunk headers (`@@ -a[,b] +c[,d] @@`, no zero start with a
//! non-zero count), ordered non-overlapping hunks, line tags (` `, `-`, `+`, an empty line counting as context),
//! declared counts met exactly, no source line outside a hunk, the "\ No newline at end of file" marker only after a
//! source line, and no content after an unterminated final line. On top of the port, every patch is applied to the
//! original's sentence lines and must give the rewrite's.

use std::fs;
use std::path::PathBuf;

use cb_faithful::unified_diff;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Default)]
struct Side {
    path: Option<String>,
    /// (1-based line number, text)
    lines: Vec<(usize, String)>,
    no_newline: bool,
}

#[derive(Debug)]
enum Op {
    Context(String),
    Delete(String),
    Insert(String),
}

#[derive(Debug)]
struct Hunk {
    old_start: usize,
    old_count: usize,
    ops: Vec<Op>,
}

#[derive(Debug, Default)]
struct File {
    original: Side,
    modified: Side,
    hunks: Vec<Hunk>,
    headers: bool,
}

fn err<T>(line: usize, msg: &str) -> Result<T, String> {
    Err(format!("patch line {line}: {msg}"))
}

/// The port of `gpui_component::diff::DiffFile::parse` (see the module docs).
fn parse(patch: &str) -> Result<Vec<File>, String> {
    let lines: Vec<&str> = patch
        .split_inclusive('\n')
        .map(|l| l.strip_suffix('\n').unwrap_or(l))
        .collect();
    let mut files = Vec::new();
    let mut current: Option<File> = None;
    let mut ix = 0;
    while ix < lines.len() {
        let line = lines[ix];
        if line.starts_with("diff --cc ")
            || line.starts_with("diff --combined ")
            || line.starts_with("@@@")
        {
            return err(ix + 1, "combined diffs are not supported");
        }
        if line.starts_with("diff --git ") {
            return err(ix + 1, "unexpected Git header (unified_diff writes none)");
        }
        if line == "-- " || line == "--" {
            if let Some(f) = current.take() {
                files.push(f);
            }
            ix += 1;
            continue;
        }
        if let Some(old) = line.strip_prefix("--- ") {
            if current.as_ref().is_some_and(|f| f.headers) {
                files.extend(current.take());
            }
            let file = current.get_or_insert_with(File::default);
            let old = header_path(old);
            ix += 1;
            let Some(new) = lines.get(ix).and_then(|l| l.strip_prefix("+++ ")) else {
                return err(ix + 1, "expected modified file header");
            };
            let new = header_path(new);
            if old.is_none() && new.is_none() {
                return err(ix + 1, "both file sides are missing");
            }
            file.original.path = old;
            file.modified.path = new;
            file.headers = true;
            ix += 1;
            continue;
        }
        if line.starts_with("@@ ") {
            let Some(file) = current.as_mut() else {
                return err(ix + 1, "hunk has no file header");
            };
            if !file.headers {
                return err(ix + 1, "hunk requires original and modified file headers");
            }
            ix = parse_hunk(file, &lines, ix)?;
            continue;
        }
        if (line.starts_with('+')
            || line.starts_with('-')
            || line.starts_with(' ')
            || line.starts_with("\\ No newline"))
            && current.as_ref().is_some_and(|f| f.headers)
        {
            return err(ix + 1, "source line outside a hunk");
        }
        ix += 1;
    }
    files.extend(current);
    if files.is_empty() && !patch.trim().is_empty() {
        return err(1, "expected a unified or Git diff");
    }
    Ok(files)
}

fn header_path(value: &str) -> Option<String> {
    let value = value.split('\t').next().unwrap_or(value);
    (value != "/dev/null").then(|| value.to_owned())
}

fn hunk_header(line: &str, number: usize) -> Result<(usize, usize, usize, usize), String> {
    let invalid = || format!("patch line {number}: invalid hunk header");
    let body = line.strip_prefix("@@ ").ok_or_else(invalid)?;
    let (ranges, _) = body.split_once(" @@").ok_or_else(invalid)?;
    let mut fields = ranges.split_whitespace();
    let old = fields
        .next()
        .and_then(|v| v.strip_prefix('-'))
        .ok_or_else(invalid)?;
    let new = fields
        .next()
        .and_then(|v| v.strip_prefix('+'))
        .ok_or_else(invalid)?;
    if fields.next().is_some() {
        return Err(invalid());
    }
    let range = |value: &str| -> Option<(usize, usize)> {
        let (start, count) = value.split_once(',').unwrap_or((value, "1"));
        let start = start.parse::<usize>().ok()?;
        let count = count.parse::<usize>().ok()?;
        if count > 0 && start == 0 || start.checked_add(count.max(1)).is_none() {
            return None;
        }
        Some((start, count))
    };
    let (os, oc) = range(old).ok_or_else(invalid)?;
    let (ns, nc) = range(new).ok_or_else(invalid)?;
    Ok((os, oc, ns, nc))
}

fn parse_hunk(file: &mut File, lines: &[&str], mut ix: usize) -> Result<usize, String> {
    let header = lines[ix];
    let (old_start, old_count, new_start, new_count) = hunk_header(header, ix + 1)?;
    let last = |side: &Side| side.lines.last().map(|(n, _)| *n);
    if last(&file.original).is_some_and(|n| n >= old_start) && old_count > 0
        || last(&file.modified).is_some_and(|n| n >= new_start) && new_count > 0
    {
        return err(ix + 1, "overlapping or unordered hunks");
    }
    if file.original.path.is_none() && old_count != 0
        || file.modified.path.is_none() && new_count != 0
    {
        return err(ix + 1, "missing file side has source lines");
    }
    ix += 1;
    let (mut old_used, mut new_used) = (0, 0);
    let mut ops = Vec::new();
    let mut last_tag: Option<u8> = None;
    while ix < lines.len() {
        let content = lines[ix];
        if content == "\\ No newline at end of file" {
            match last_tag {
                Some(b'-') => file.original.no_newline = true,
                Some(b'+') => file.modified.no_newline = true,
                Some(b' ') => {
                    file.original.no_newline = true;
                    file.modified.no_newline = true;
                }
                _ => return err(ix + 1, "newline marker has no preceding source line"),
            }
            last_tag = None;
            ix += 1;
            continue;
        }
        if old_used == old_count && new_used == new_count {
            break;
        }
        let tag = content.as_bytes().first().copied().unwrap_or(b' ');
        if !matches!(tag, b' ' | b'+' | b'-') {
            return err(ix + 1, "hunk ended before its declared line counts");
        }
        let text = content.get(1..).unwrap_or_default().to_owned();
        if tag != b'+' && file.original.no_newline || tag != b'-' && file.modified.no_newline {
            return err(ix + 1, "source continues after an unterminated final line");
        }
        match tag {
            b' ' => {
                if old_used >= old_count || new_used >= new_count {
                    return err(ix + 1, "hunk exceeds declared line counts");
                }
                file.original
                    .lines
                    .push((old_start + old_used, text.clone()));
                file.modified
                    .lines
                    .push((new_start + new_used, text.clone()));
                ops.push(Op::Context(text));
                old_used += 1;
                new_used += 1;
            }
            b'-' => {
                if old_used >= old_count {
                    return err(ix + 1, "hunk exceeds original line count");
                }
                file.original
                    .lines
                    .push((old_start + old_used, text.clone()));
                ops.push(Op::Delete(text));
                old_used += 1;
            }
            _ => {
                if new_used >= new_count {
                    return err(ix + 1, "hunk exceeds modified line count");
                }
                file.modified
                    .lines
                    .push((new_start + new_used, text.clone()));
                ops.push(Op::Insert(text));
                new_used += 1;
            }
        }
        last_tag = Some(tag);
        ix += 1;
    }
    if old_used != old_count || new_used != new_count {
        return err(ix + 1, "hunk ended before its declared line counts");
    }
    file.hunks.push(Hunk {
        old_start: old_start + usize::from(old_count == 0),
        old_count,
        ops,
    });
    Ok(ix)
}

/// The sentence lines `unified_diff` diffs (its documented splitting rule).
fn sentence_lines(text: &str) -> Vec<String> {
    text.split_sentence_bounds()
        .map(|s| {
            s.split(|c: char| c.is_whitespace() || c.is_control())
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|l| !l.is_empty())
        .collect()
}

/// Applies the parsed hunks to `old`, checking every context and deleted line.
fn apply(file: &File, old: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut pos = 0; // next old line (0-based) not yet copied
    for h in &file.hunks {
        let start = h.old_start - 1;
        if start < pos || start > old.len() {
            return Err(format!("hunk at {} out of order", h.old_start));
        }
        out.extend_from_slice(&old[pos..start]);
        pos = start;
        let mut consumed = 0;
        for op in &h.ops {
            match op {
                Op::Context(t) | Op::Delete(t) => {
                    if old.get(pos).is_none_or(|o| o != t) {
                        return Err(format!(
                            "line {} is {:?}, patch says {t:?}",
                            pos + 1,
                            old.get(pos)
                        ));
                    }
                    if let Op::Context(t) = op {
                        out.push(t.clone());
                    }
                    pos += 1;
                    consumed += 1;
                }
                Op::Insert(t) => out.push(t.clone()),
            }
        }
        if consumed != h.old_count {
            return Err("hunk count mismatch".into());
        }
    }
    out.extend_from_slice(&old[pos..]);
    Ok(out)
}

#[track_caller]
fn assert_parses(original: &str, rewrite: &str) {
    let patch = unified_diff(original, rewrite);
    assert!(!patch.contains('\r'), "{patch:?}");
    assert!(patch.is_empty() || patch.ends_with('\n'), "{patch:?}");
    let files = parse(&patch).unwrap_or_else(|e| panic!("{e}\n{patch}"));
    let (old, new) = (sentence_lines(original), sentence_lines(rewrite));
    if old == new {
        assert!(patch.is_empty() && files.is_empty(), "{patch:?}");
        return;
    }
    assert_eq!(files.len(), 1, "{patch}");
    let file = &files[0];
    assert_eq!(file.original.path.as_deref(), Some("original"));
    assert_eq!(file.modified.path.as_deref(), Some("rewrite"));
    assert!(!file.hunks.is_empty());
    assert_eq!(
        apply(file, &old).unwrap_or_else(|e| panic!("{e}\n{patch}")),
        new,
        "{patch}"
    );
}

#[test]
fn handwritten_cases_parse_and_apply() {
    let cases = [
        ("", ""),
        ("", "A new note."),
        ("An old note.", ""),
        ("Same.", "Same."),
        ("One. Two. Three.", "One. Two. Three."),
        (
            "Habits compound. Maybe slowly.\nThey shape us.",
            "Habits compound. Perhaps slowly.\nThey shape us.",
        ),
        (
            "A. B. C. D. E. F. G. H. I. J. K. L.",
            "A. B. X. D. E. F. G. H. I. J. Y. L.",
        ),
        (
            "First line\r\nsecond line\r\n\r\nthird.",
            "First line\nsecond, changed\n\nthird.",
        ),
        (
            "- a list item\n- another",
            "+ a plus line\n-- double dash\n--- triple dash\n@@ -1 +1 @@",
        ),
        (
            "\\ No newline at end of file",
            "\\ No newline at end of file, really",
        ),
        ("Tabs\tand  spaces   collapse.", "Tabs and spaces collapse."),
        ("Ça ne va pas… vraiment ?", "Ça va… vraiment !"),
        ("Line one.\u{2028}Line two.", "Line one. Line 2."),
    ];
    for (a, b) in cases {
        assert_parses(a, b);
    }
}

#[test]
fn long_texts_with_distant_changes_make_several_hunks() {
    let original: String = (1..=40)
        .map(|i| format!("Sentence number {i} is here. "))
        .collect();
    let rewrite = original
        .replace("number 3 is", "number three is")
        .replace("number 30 is", "number thirty is");
    let patch = unified_diff(&original, &rewrite);
    let files = parse(&patch).unwrap_or_else(|e| panic!("{e}\n{patch}"));
    assert_eq!(files[0].hunks.len(), 2, "{patch}");
    assert_parses(&original, &rewrite);
}

#[test]
fn every_labelled_pair_parses() {
    #[derive(serde::Deserialize)]
    struct Pair {
        original: String,
        rewrite: String,
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../eval/faithful");
    let mut n = 0;
    for entry in fs::read_dir(dir).expect("eval/faithful exists") {
        let path = entry.expect("dir entry").path();
        if path.extension().is_none_or(|x| x != "jsonl") {
            continue;
        }
        for line in fs::read_to_string(&path)
            .expect("readable")
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            let p: Pair = serde_json::from_str(line).expect("valid pair");
            assert_parses(&p.original, &p.rewrite);
            n += 1;
        }
    }
    assert!(n >= 60);
}

#[test]
fn the_port_rejects_what_gpui_component_rejects() {
    assert!(
        parse("--- a\n+++ b\n@@ -1,2 +1,2 @@\n a\n-b\n").is_err(),
        "short hunk"
    );
    assert!(
        parse("--- a\n+++ b\n@@ -1 +1 @@\n a\n b\n").is_err(),
        "context line after a full hunk"
    );
    assert!(
        parse("--- a\n+++ b\n@@ -1 +1 @@\n a\nfree text\n").is_ok(),
        "other lines are extended headers"
    );
    assert!(
        parse("--- a\n+++ b\n@@ -1 +1 @@\n a\n+b\n").is_err(),
        "source line outside a hunk"
    );
    assert!(parse("--- a\n@@ -1 +1 @@\n a\n").is_err(), "missing +++");
    assert!(parse("@@ -1 +1 @@\n a\n").is_err(), "no file header");
    assert!(
        parse("--- a\n+++ b\n@@ -0,1 +1 @@\n a\n").is_err(),
        "zero start with a count"
    );
    assert!(
        parse("--- a\n+++ b\n@@ -2 +2 @@\n a\n@@ -1 +1 @@\n b\n").is_err(),
        "unordered hunks"
    );
    assert!(parse("not a diff").is_err());
    assert!(parse("").is_ok_and(|f| f.is_empty()));
}
