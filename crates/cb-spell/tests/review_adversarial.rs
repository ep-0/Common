//! Adversarial review tests for cb-spell (review round). Each test names the weakness it probes.
//!
//! Timing tests print their measurements (`-- --nocapture`) and assert only generous bounds, so they flag
//! algorithmic blow-ups rather than machine noise.

#![allow(
    clippy::single_range_in_vec_init,
    reason = "expected values are lists of misspelled byte ranges, some with one element"
)]

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use cb_spell::Speller;

fn shared() -> &'static Speller {
    static SPELLER: OnceLock<Speller> = OnceLock::new();
    SPELLER.get_or_init(|| {
        let dir = tempfile::tempdir().expect("create a temporary directory");
        Speller::load_bundled(dir.path().join("user.dic")).expect("load the bundled dictionary")
    })
}

fn flagged<'a>(speller: &Speller, paragraph: &'a str) -> Vec<&'a str> {
    speller
        .check_paragraph(paragraph)
        .iter()
        .map(|r| &paragraph[r.clone()])
        .collect()
}

// ------------------------------------------------------------------------------------------------------------------
// 1. Fenced code blocks that contain a blank line.
//
// The editor splits a document into blank-line bounded paragraphs (cb_text::md::paragraphs does exactly that and is
// not fence-aware). A fenced block with a blank line inside therefore reaches check_paragraph as two or more
// paragraphs. The paragraph holding the closing fence used to see that fence as an *opening* fence and check every
// code line above it; it is now read as a closing fence (a bare fence on the paragraph's last line, with no fence
// before it). A middle paragraph has no fence at all and is checked whole: that case needs a fence-aware caller
// (contract-change request for cb-text), see the ignored test below.
// ------------------------------------------------------------------------------------------------------------------

#[test]
fn review_fenced_block_split_at_a_blank_line_is_not_checked() {
    let speller = shared();
    let document = "Intro text.\n\n```rust\nfn main() {\n    let teh = 1;\n\n    let wrod = parse_cfg(teh);\n    println!(\"{wrod}\");\n}\n```\n\nAfter the block.";
    // What cb_text::md::paragraphs yields for this document (blank-line bounded blocks).
    let paragraphs: Vec<&str> = document.split("\n\n").collect();
    assert_eq!(paragraphs.len(), 4, "{paragraphs:?}");
    let mut flagged_in_code = Vec::new();
    for p in &paragraphs[1..3] {
        flagged_in_code.extend(flagged(speller, p));
    }
    assert!(
        flagged_in_code.is_empty(),
        "code inside a fenced block was spell checked: {flagged_in_code:?}"
    );
}

#[test]
#[ignore = "needs fence-aware paragraph splitting by the caller (contract-level); run with --ignored"]
fn review_fenced_block_middle_piece_is_not_checked() {
    let speller = shared();
    // Two blank lines inside the block: the middle piece holds no fence.
    let document = "```\nfirst teh\n\nmiddle wrod\n\nlast teh\n```";
    let flagged_in_code: Vec<&str> = document
        .split("\n\n")
        .flat_map(|p| flagged(speller, p))
        .collect();
    assert!(
        flagged_in_code.is_empty(),
        "code inside a fenced block was spell checked: {flagged_in_code:?}"
    );
}

// ------------------------------------------------------------------------------------------------------------------
// 2. Unicode robustness: no panic, and the range invariants hold, for text built from characters that trip case
// mapping and segmentation (multi-char case mappings, combining marks, ligatures, ZWJ emoji, bidi controls, RTL and
// Indic scripts, hyphens, apostrophes, dots, Markdown punctuation).
// ------------------------------------------------------------------------------------------------------------------

const ALPHABET: &[&str] = &[
    "a",
    "e",
    "t",
    "s",
    "I",
    "A",
    "ß",
    "ẞ",
    "İ",
    "ı",
    "ǅ",
    "ǆ",
    "Ǆ",
    "ŉ",
    "ﬁ",
    "ﬀ",
    "ς",
    "Σ",
    "ΐ",
    "\u{0301}",
    "\u{0308}",
    "\u{200D}",
    "\u{200B}",
    "\u{00AD}",
    "\u{2060}",
    "\u{FEFF}",
    "\u{202E}",
    "\u{2028}",
    "’",
    "'",
    "-",
    "\u{2010}",
    ".",
    ":",
    "·",
    "_",
    "`",
    "~",
    "#",
    "@",
    "[",
    "]",
    "(",
    ")",
    "<",
    ">",
    "&",
    ";",
    " ",
    " ",
    " ",
    "\n",
    "\r\n",
    "👩\u{200D}🔬",
    "🇺🇸",
    "ש",
    "ل",
    "ह\u{093F}",
    "한",
    "ж",
    "Ǳ",
    "ﬆ",
    "Å",
    "Å",
    "ǰ",
    "ΰ",
    "ﬃ",
    "1",
];

#[test]
fn review_unicode_fuzz_never_panics_and_ranges_hold() {
    let speller = shared();
    let mut rng = common::Rng::new(0xC0FFEE);
    let mut words_seen = Vec::new();
    for _ in 0..4_000 {
        let len = 1 + rng.below(60);
        let mut p = String::new();
        for _ in 0..len {
            p.push_str(rng.pick(ALPHABET));
        }
        let result = catch_unwind(AssertUnwindSafe(|| speller.check_paragraph(&p)));
        let ranges = match result {
            Ok(r) => r,
            Err(_) => panic!("check_paragraph panicked on {p:?}"),
        };
        let mut last_end = 0;
        for r in ranges.iter() {
            assert!(
                r.start >= last_end && r.start < r.end && r.end <= p.len(),
                "bad ranges {ranges:?} for {p:?}"
            );
            assert!(
                p.is_char_boundary(r.start) && p.is_char_boundary(r.end),
                "{ranges:?} in {p:?}"
            );
            last_end = r.end;
            if words_seen.len() < 400 {
                words_seen.push(p[r.clone()].to_owned());
            }
        }
    }
    for w in &words_seen {
        if catch_unwind(AssertUnwindSafe(|| speller.suggest(w))).is_err() {
            panic!("suggest panicked on {w:?}");
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------
// 3. Pathological inputs to the skip rules and to suggest: CPU must stay bounded.
// ------------------------------------------------------------------------------------------------------------------

fn time<R>(f: impl FnOnce() -> R) -> (R, Duration) {
    let start = Instant::now();
    let r = f();
    (r, start.elapsed())
}

#[test]
fn review_pathological_paragraphs_stay_near_linear() {
    let speller = shared();
    // Each unclosed "<!--" keeps a regex thread alive to the end of the paragraph while later matches (@a) are
    // found, so every find_iter step rescans the tail.
    let cases: &[(&str, &str)] = &[
        ("unclosed html comments", "<!-- @a "),
        ("unclosed link titles", "](x \"@a "),
        ("unclosed citations", "[x @a #t "),
        ("unclosed backticks", "` x "),
        ("e-mail like", "a.b.c@d "),
    ];
    for (name, unit) in cases {
        let small = unit.repeat(2_000);
        let large = unit.repeat(8_000);
        let (_, t_small) = time(|| speller.check_paragraph(&small));
        let (_, t_large) = time(|| speller.check_paragraph(&large));
        let ratio = t_large.as_secs_f64() / t_small.as_secs_f64().max(1e-6);
        eprintln!(
            "review: {name}: {} bytes {t_small:?}, {} bytes {t_large:?} (x{ratio:.1} for x4 input)",
            small.len(),
            large.len()
        );
        assert!(
            t_large < Duration::from_secs(2),
            "{name}: {} bytes took {t_large:?}",
            large.len()
        );
    }
}

#[test]
fn review_suggest_on_long_words_is_bounded() {
    let speller = shared();
    for (name, word) in [
        ("30 chars", "antidisestablishmentarianismx".to_owned()),
        (
            "60 chars",
            "pneumonoultramicroscopicsilicovolcanoconiosisqwertyzxcvbnmlk".to_owned(),
        ),
        ("120 chars", "abcdefghij".repeat(12)),
        ("359 chars", "abcdefghijklm".repeat(27) + "ab"),
    ] {
        let (s, t) = time(|| speller.suggest(&word));
        eprintln!("review: suggest {name}: {t:?}, {} suggestions", s.len());
        // The read lock on the dictionary is held for this whole time (a pending learn, and every uncached check
        // queued behind it, waits). Hunspell stops suggesting past 100 characters; one second is generous.
        assert!(t < Duration::from_secs(1), "suggest {name} took {t:?}");
    }
}

// The most common English typo at the start of a sentence: spellbook ranks capitalized dictionary entries ("Eh",
// "Th", "Te", "Tet", "Ted", "Meh") before "The" (its 9th raw suggestion), so the 6-item cut drops it.
#[test]
fn review_capitalized_typo_suggests_the_capitalized_word() {
    let speller = shared();
    let teh = speller.suggest("Teh");
    assert!(
        teh.iter().take(5).any(|s| s == "The"),
        "\"The\" is not among the first 5 suggestions for \"Teh\": {teh:?}"
    );
}

// ------------------------------------------------------------------------------------------------------------------
// 4. learn() with a full paragraph cache: it re-checks every flagged word of every cached paragraph while holding
// the dictionary write lock and the cache mutex, so every check_paragraph (even a cache hit) waits for it.
// ------------------------------------------------------------------------------------------------------------------

#[test]
fn review_learn_with_a_full_cache() {
    let dir = tempfile::tempdir().unwrap();
    let speller = Speller::load_bundled(dir.path().join("user.dic")).unwrap();
    // A non-English paragraph under en_US: every word is flagged (typical for quoted Latin or German passages).
    let latin = "Omnia quae ad vitam pertinent cotidie meditanda sunt ut animus semper paratus sit";
    let (_, fill) = time(|| {
        for i in 0..32_768 {
            let _ = speller.check_paragraph(&format!("{latin} {i}"));
        }
    });
    let (r, t) = time(|| speller.learn("Zettelkasten"));
    r.unwrap();
    eprintln!("review: filling the cache took {fill:?}; learn with a full cache took {t:?}");
    assert!(
        t < Duration::from_secs(2),
        "learn stalled spell checking for {t:?}"
    );
}

// ------------------------------------------------------------------------------------------------------------------
// 5. Realistic prose throughput: this repository's own DESIGN.md (real English with technical terms, Markdown and
// code), scaled to 50k words. The synthetic Zipf prose of tests/perf.rs is dominated by short, common, uninflected
// words, which are the cheapest lookups.
// ------------------------------------------------------------------------------------------------------------------

#[test]
fn review_real_prose_throughput() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/DESIGN.md");
    let Ok(text) = std::fs::read_to_string(&path) else {
        eprintln!("review: {} not found, skipped", path.display());
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let paragraphs: Vec<&str> = text.split("\n\n").collect();
    let words: usize = text.split_whitespace().count();
    // Best of three fresh spellers (each pass must be uncached), so machine load does not fail the test.
    let mut best: Option<(usize, Duration)> = None;
    for _ in 0..3 {
        let speller = Speller::load_bundled(dir.path().join("user.dic")).unwrap();
        // Warm up on a different text.
        for p in common::prose(1, 5_000) {
            let _ = speller.check_paragraph(&p.text);
        }
        let run = time(|| {
            paragraphs
                .iter()
                .map(|p| speller.check_paragraph(p).len())
                .sum::<usize>()
        });
        if best.is_none_or(|b| run.1 < b.1) {
            best = Some(run);
        }
    }
    let (flags, t) = best.unwrap();
    let per_50k = t.mul_f64(50_000.0 / words as f64);
    eprintln!(
        "review: DESIGN.md {words} words, {} paragraphs, {flags} ranges flagged, {t:?} uncached = {per_50k:?} per 50k \
         words ({} build)",
        paragraphs.len(),
        if cfg!(debug_assertions) {
            "unoptimized"
        } else {
            "optimized"
        }
    );
    if !cfg!(debug_assertions) {
        assert!(
            per_50k <= Duration::from_millis(30),
            "{per_50k:?} per 50k words of real prose, over the 30 ms budget"
        );
    }
}
