//! Corpus checker for the Common Book Markdown round-trip corpus.
//!
//! Usage: corpus-check <corpus-dir> [--quiet] [filter-substring]
//!
//! For every `*.md` file listed in `<corpus-dir>/MANIFEST.json` it:
//!   1. reports byte-level facts (BOM, line endings, final newline, trailing
//!      whitespace, longest line) and checks them against `bytes` in the manifest;
//!   2. parses with pulldown-cmark 0.13 (tables, footnotes, strikethrough,
//!      task lists, YAML metadata blocks) and prints the event stream with byte
//!      ranges and nesting;
//!   3. checks `expect_events` (substrings that must appear in some event line)
//!      and `absent_events` (substrings that must not appear);
//!   4. reports source bytes NOT covered by any top-level event range (these are
//!      what a range-slicing serializer must carry along: link reference
//!      definitions, blank-line runs, etc.);
//!   5. if `toggle_bold` is present, applies the `before` -> `after` edit (the
//!      `before` snippet must occur exactly once), reparses, and checks that the
//!      Strong count changed by exactly +1 (op "add") or -1 (op "remove") while
//!      the concatenated plain text is unchanged.
//! Exit code 1 if any check fails.

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};
use serde_json::Value;
use std::ops::Range;
use std::path::Path;

fn opts() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
}

fn q(s: &str) -> String {
    let d = format!("{s:?}");
    if d.chars().count() > 70 {
        let head: String = d.chars().take(64).collect();
        format!("{head}...\"[{}B]", s.len())
    } else {
        d
    }
}

fn tag_str(t: &Tag) -> String {
    match t {
        Tag::Heading { level, .. } => format!("Heading({level:?})"),
        Tag::CodeBlock(CodeBlockKind::Fenced(info)) => format!("CodeBlock(Fenced {})", q(info)),
        Tag::CodeBlock(CodeBlockKind::Indented) => "CodeBlock(Indented)".into(),
        Tag::List(start) => format!("List({start:?})"),
        Tag::FootnoteDefinition(l) => format!("FootnoteDefinition({})", q(l)),
        Tag::Link { link_type, dest_url, title, id } => {
            format!("Link({link_type:?} url={} title={} id={})", q(dest_url), q(title), q(id))
        }
        Tag::Image { link_type, dest_url, title, id } => {
            format!("Image({link_type:?} url={} title={} id={})", q(dest_url), q(title), q(id))
        }
        other => format!("{other:?}"),
    }
}

fn ev_str(e: &Event) -> String {
    match e {
        Event::Start(t) => format!("+{}", tag_str(t)),
        Event::End(t) => format!("-{t:?}"),
        Event::Text(s) => format!("Text({})", q(s)),
        Event::Code(s) => format!("Code({})", q(s)),
        Event::Html(s) => format!("Html({})", q(s)),
        Event::InlineHtml(s) => format!("InlineHtml({})", q(s)),
        Event::FootnoteReference(s) => format!("FootnoteReference({})", q(s)),
        other => format!("{other:?}"),
    }
}

struct Parsed {
    lines: Vec<String>, // "event" strings without ranges, for matching
    dump: Vec<String>,  // indented, with ranges
    top: Vec<Range<usize>>,
    strong: usize,
    plain: String,
}

fn parse(text: &str) -> Parsed {
    let mut p = Parsed { lines: vec![], dump: vec![], top: vec![], strong: 0, plain: String::new() };
    let mut depth = 0usize;
    for (ev, r) in Parser::new_ext(text, opts()).into_offset_iter() {
        if matches!(ev, Event::End(_)) {
            depth = depth.saturating_sub(1);
        }
        if depth == 0 && !matches!(ev, Event::End(_)) {
            p.top.push(r.clone());
        }
        match &ev {
            Event::Start(Tag::Strong) => p.strong += 1,
            Event::Text(s) | Event::Code(s) => p.plain.push_str(s),
            _ => {}
        }
        let s = ev_str(&ev);
        p.dump.push(format!("{:>5}..{:<5} {}{}", r.start, r.end, "  ".repeat(depth), s));
        p.lines.push(s);
        if matches!(ev, Event::Start(_)) {
            depth += 1;
        }
    }
    p
}

fn uncovered(text: &str, top: &[Range<usize>]) -> Vec<(usize, usize)> {
    let mut covered = vec![false; text.len()];
    for r in top {
        for c in covered.iter_mut().take(r.end.min(text.len())).skip(r.start) {
            *c = true;
        }
    }
    let b = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if !covered[i] {
            let s = i;
            while i < b.len() && !covered[i] {
                i += 1;
            }
            if b[s..i].iter().any(|c| !c.is_ascii_whitespace()) {
                out.push((s, i));
            }
        } else {
            i += 1;
        }
    }
    out
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = Path::new(args.first().expect("usage: corpus-check <dir> [--quiet] [filter]"));
    let quiet = args.iter().any(|a| a == "--quiet");
    let filter = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();

    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("MANIFEST.json")).expect("read MANIFEST.json"))
            .expect("MANIFEST.json is valid JSON");
    let files = manifest["files"].as_array().expect("files[]");
    let mut failures: Vec<String> = vec![];

    // Manifest <-> directory consistency.
    let mut on_disk: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    on_disk.sort();
    let listed: Vec<String> = files.iter().map(|f| f["file"].as_str().unwrap().to_string()).collect();
    for n in &on_disk {
        if !listed.contains(n) {
            failures.push(format!("{n}: on disk but not in MANIFEST"));
        }
    }
    for n in &listed {
        if !on_disk.contains(n) {
            failures.push(format!("{n}: in MANIFEST but not on disk"));
        }
    }

    for f in files {
        let name = f["file"].as_str().unwrap();
        if let Some(flt) = &filter {
            if !name.contains(flt.as_str()) {
                continue;
            }
        }
        let mut fail = |m: String| failures.push(format!("{name}: {m}"));
        let Ok(raw) = std::fs::read(dir.join(name)) else {
            fail("cannot read".into());
            continue;
        };
        let Ok(full) = String::from_utf8(raw.clone()) else {
            fail("not UTF-8".into());
            continue;
        };
        // ---- byte facts
        let bom = full.starts_with('\u{FEFF}');
        let text = full.strip_prefix('\u{FEFF}').unwrap_or(&full);
        let crlf = raw.windows(2).filter(|w| w == b"\r\n").count();
        let lf = raw.iter().filter(|&&c| c == b'\n').count();
        let cr = raw.iter().filter(|&&c| c == b'\r').count();
        let eol = match (crlf, lf - crlf, cr - crlf) {
            (0, 0, 0) => "none",
            (0, _, 0) => "lf",
            (_, 0, 0) => "crlf",
            _ => "mixed",
        };
        let final_nl = raw.last() == Some(&b'\n');
        let tws = text
            .split('\n')
            .filter(|l| l.trim_end_matches('\r').ends_with([' ', '\t']))
            .count();
        let maxline = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0);
        println!(
            "=== {name}  bytes={} bom={bom} eol={eol} (crlf={crlf} lf_total={lf}) final_newline={final_nl} trailing_ws_lines={tws} longest_line_chars={maxline}",
            raw.len()
        );
        if let Some(b) = f.get("bytes") {
            if let Some(x) = b.get("bom").and_then(Value::as_bool) {
                if x != bom {
                    fail(format!("bytes.bom expected {x}, got {bom}"));
                }
            }
            if let Some(x) = b.get("eol").and_then(Value::as_str) {
                if x != eol {
                    fail(format!("bytes.eol expected {x}, got {eol}"));
                }
            }
            if let Some(x) = b.get("final_newline").and_then(Value::as_bool) {
                if x != final_nl {
                    fail(format!("bytes.final_newline expected {x}, got {final_nl}"));
                }
            }
            if let Some(x) = b.get("trailing_ws_lines").and_then(Value::as_u64) {
                if x as usize != tws {
                    fail(format!("bytes.trailing_ws_lines expected {x}, got {tws}"));
                }
            }
            if let Some(x) = b.get("min_longest_line_chars").and_then(Value::as_u64) {
                if (maxline as u64) < x {
                    fail(format!("longest line {maxline} < {x}"));
                }
            }
        }
        if bom {
            let rawp = parse(&full);
            let strippedp = parse(text);
            let same = rawp.lines == strippedp.lines;
            println!("  [bom] event stream with BOM left in == stream after stripping BOM: {same}");
            if !same {
                println!("  [bom] first events WITH BOM: {:?}", &rawp.lines[..rawp.lines.len().min(4)]);
            }
            println!("  [bom] offsets below are relative to the text AFTER the 3-byte BOM");
        }
        // ---- parse
        let p = parse(text);
        if !quiet {
            for l in &p.dump {
                println!("{l}");
            }
        }
        for (s, e) in uncovered(text, &p.top) {
            println!("  [uncovered {s}..{e}] {}", q(&text[s..e]));
        }
        let joined = p.lines.join("\n");
        for x in f["expect_events"].as_array().into_iter().flatten() {
            let x = x.as_str().unwrap();
            if !joined.contains(x) {
                fail(format!("expected event substring not found: {x}"));
            }
        }
        for x in f["absent_events"].as_array().into_iter().flatten() {
            let x = x.as_str().unwrap();
            if joined.contains(x) {
                fail(format!("forbidden event substring present: {x}"));
            }
        }
        if let Some(n) = f.get("expect_uncovered").and_then(Value::as_u64) {
            let got = uncovered(text, &p.top).len() as u64;
            if got != n {
                fail(format!("expected {n} uncovered non-blank spans, got {got}"));
            }
        }
        // ---- toggle-bold
        let tb = &f["invariant"]["toggle_bold"];
        if let (Some(before), Some(after)) = (tb.get("before").and_then(Value::as_str), tb.get("after").and_then(Value::as_str)) {
            let op = tb.get("op").and_then(Value::as_str).unwrap_or("add");
            let hits = text.matches(before).count();
            if hits != 1 {
                fail(format!("toggle_bold.before occurs {hits} times (need exactly 1): {before:?}"));
            } else {
                let edited = text.replacen(before, after, 1);
                let pe = parse(&edited);
                let want = if op == "remove" { p.strong as i64 - 1 } else { p.strong as i64 + 1 };
                let ok_count = pe.strong as i64 == want;
                let ok_plain = pe.plain == p.plain;
                println!(
                    "  [toggle_bold {op}] {:?} -> {:?}: strong {} -> {} (want {want}) plain_text_unchanged={ok_plain}",
                    before, after, p.strong, pe.strong
                );
                if !ok_count {
                    fail(format!("toggle_bold: Strong count {} -> {}, wanted {want}", p.strong, pe.strong));
                }
                if !ok_plain {
                    fail("toggle_bold: plain text changed".into());
                }
            }
        }
        // ---- trap: an edit that LOOKS like adding bold but does not parse as Strong
        let tr = &f["invariant"]["toggle_bold_trap"];
        if let (Some(before), Some(after)) = (tr.get("before").and_then(Value::as_str), tr.get("after").and_then(Value::as_str)) {
            let hits = text.matches(before).count();
            if hits != 1 {
                fail(format!("toggle_bold_trap.before occurs {hits} times (need exactly 1): {before:?}"));
            } else {
                let pe = parse(&text.replacen(before, after, 1));
                println!(
                    "  [toggle_bold_trap] {:?} -> {:?}: strong {} -> {} (trap confirmed if unchanged)",
                    before, after, p.strong, pe.strong
                );
                if pe.strong > p.strong {
                    fail("toggle_bold_trap: naive edit DID produce Strong; trap claim is wrong".into());
                }
            }
        }
    }

    println!("\n==== SUMMARY: {} manifest entries, {} .md files on disk", listed.len(), on_disk.len());
    if failures.is_empty() {
        println!("ALL CHECKS PASSED");
    } else {
        for m in &failures {
            println!("FAIL {m}");
        }
        println!("{} FAILURE(S)", failures.len());
        std::process::exit(1);
    }
}
