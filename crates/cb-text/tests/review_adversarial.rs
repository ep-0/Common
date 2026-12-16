//! Adversarial review tests for cb-text. Each test asserts the behaviour the design requires; the ones marked
//! FAILS demonstrate a defect found in review and are expected to pass once it is fixed.

use std::time::{Duration, Instant};

use cb_text::capture::{ChipKind, parse_capture};
use cb_text::cite::base_key;
use cb_text::md::{counts, outline, strip_markup};

/// FAILS: when a quotation opens the capture, any prose after a dash becomes the stated author. The grammar's
/// author is stored as `AuthorBasis::UserStated` (§4.1, §5.1 `stated_author`) and feeds the permanent cite key, so
/// a note like `"Ship it" ~ maybe tomorrow` gets the user-stated author "maybe tomorrow".
#[test]
fn leading_quote_does_not_turn_prose_into_an_author() {
    for raw in [
        "\"Be here now\" - a phrase I keep coming back to",
        "\"Done is better than perfect\" -- not sure I agree",
        "\"Ship it\" ~ maybe tomorrow #work",
        "“Memento mori” — reminder to self, every morning",
        "\"stop\" - and then he left",
    ] {
        let p = parse_capture(raw);
        assert_eq!(p.author, None, "prose taken as the author of {raw:?}");
        assert!(
            !p.chips.iter().any(|c| c.kind == ChipKind::Author),
            "author chip for {raw:?}"
        );
    }
    // Controls: real attributions keep working.
    let p = parse_capture("\"Hell is other people.\" — Sartre, No Exit");
    assert_eq!(p.author.as_deref(), Some("Sartre"));
    let p = parse_capture("“The map is not the territory.” -- Alfred Korzybski");
    assert_eq!(p.author.as_deref(), Some("Alfred Korzybski"));
}

/// FAILS: `#private` inside a detected quotation is ignored, so the entry is not private and its generated
/// queries may leave the machine (§0.3). The grammar line for `#private` has no "outside quotes" qualifier, and a
/// quotation region can be mis-detected (a curly opening quote closed by a later inch mark).
#[test]
fn private_marker_is_honoured_everywhere() {
    for raw in [
        "“Vinyl is back #private and 12\" records sell",
        "\"keep this #private\" #journal",
        "“Note to self #private”",
    ] {
        assert!(parse_capture(raw).private, "not private: {raw:?}");
    }
}

/// FAILS: an essay that opens with a `---` rule is read as YAML front matter up to the next `---`, so those
/// paragraphs vanish from strip_markup (spell check, embeddings), counts and outline.
#[test]
fn leading_rule_is_not_front_matter() {
    let doc =
        "---\nThe essay opens here.\n\nSecond paragraph.\n\n---\n\n# Part two\n\nMore text.\n";
    let plain = strip_markup(doc);
    assert!(
        plain.contains("The essay opens here.") && plain.contains("Second paragraph."),
        "prose dropped: {plain:?}"
    );
    assert_eq!(counts(doc).words, 10, "stripped to {plain:?}");

    let epigraph = "---\nAn opening line under a rule.\n---\n\n# Heading\n\nBody.\n";
    let plain = strip_markup(epigraph);
    assert!(
        plain.contains("An opening line under a rule."),
        "epigraph dropped: {plain:?}"
    );

    // Control: real front matter is still removed.
    let fm = "---\ntitle: On Leisure\ntags: [idleness]\n---\n\n# H\n\nBody\n";
    assert_eq!(strip_markup(fm), "H\n\nBody");
    assert_eq!(outline(fm).len(), 1);
}

fn min_time(f: impl Fn()) -> Duration {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// FAILS: `quote_regions` rescans the rest of the input for every opening quote without a closing one, so
/// `parse_capture` (run on every CaptureBar keystroke, §1 F1) is quadratic in the number of unmatched openers. A
/// 24 KB pasted excerpt whose quotes all came out as “ takes about 18 ms in release (a whole frame) and 335 ms in
/// debug; 100 KB takes over a second.
#[test]
fn unmatched_opening_quotes_scale_linearly() {
    let small = "“x ".repeat(1_500);
    let large = "“x ".repeat(6_000);
    let t_small = min_time(|| {
        let _ = parse_capture(&small);
    });
    let t_large = min_time(|| {
        let _ = parse_capture(&large);
    });
    let ratio = t_large.as_secs_f64() / t_small.as_secs_f64().max(1e-6);
    // 4x the input: linear is about 4x, quadratic about 16x.
    assert!(
        ratio < 9.0,
        "4x input took {ratio:.1}x as long ({t_small:?} -> {t_large:?})"
    );
}

/// FAILS: the comma rule takes everything before the first comma as the surname, so the common
/// "Given Surname, Jr." form yields a key built from the whole name.
#[test]
fn surname_before_a_generational_suffix() {
    assert_eq!(
        base_key(
            Some("Martin Luther King, Jr."),
            Some("Letters"),
            None,
            None,
            ""
        ),
        "king-letters"
    );
    assert_eq!(
        base_key(Some("Sammy Davis, Jr."), Some("Letters"), None, None, ""),
        "davis-letters"
    );
    // Control: inverted names still work.
    assert_eq!(
        base_key(
            Some("King, Martin Luther, Jr."),
            Some("Letters"),
            None,
            None,
            ""
        ),
        "king-letters"
    );
}
