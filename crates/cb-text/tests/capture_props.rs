//! Properties of the capture grammar (§12 `cb-text`): parsing never alters the text, every span is valid, and
//! `normalize_for_dupe` is stable. Plus the duplicate-normalization table.

use cb_text::capture::{ChipKind, heuristic_kind, normalize_for_dupe, parse_capture};
use cb_types::EntryKind;
use proptest::prelude::*;

#[test]
fn normalize_for_dupe_table() {
    let cases: &[(&str, &str)] = &[
        (
            "We suffer more often in imagination than in reality.",
            "we suffer more often in imagination than in reality",
        ),
        (
            "“We suffer more often in imagination than in reality”",
            "we suffer more often in imagination than in reality",
        ),
        ("  We   SUFFER\tmore\noften… ", "we suffer more often"),
        ("Don’t panic", "dont panic"),
        ("Don't panic", "dont panic"),
        ("well-being", "wellbeing"),
        ("well — being", "well being"),
        ("Straße", "strasse"),
        ("ＦＵＬＬ width", "full width"),
        ("ﬁne", "fine"),
        ("café", "café"),
        ("cafe\u{301}", "café"),
        ("1 + 1 = 2", "1 + 1 = 2"),
        ("«Bonjour», dit-il.", "bonjour ditil"),
        ("", ""),
        ("?!…", ""),
    ];
    for &(input, want) in cases {
        assert_eq!(normalize_for_dupe(input), want, "{input:?}");
    }
}

#[test]
fn heuristic_kind_table() {
    let cases: &[(&str, EntryKind)] = &[
        ("What would Seneca make of email?", EntryKind::Question),
        ("¿Qué es la vida?", EntryKind::Question),
        (
            "“We suffer more in imagination than in reality.” — Seneca",
            EntryKind::Quote,
        ),
        ("Read https://example.com/essay later", EntryKind::Reference),
        ("doi:10.1000/182", EntryKind::Reference),
        (
            "Noticed that I write more in the morning.",
            EntryKind::Observation,
        ),
        ("Writing is thinking made visible.", EntryKind::Thought),
        ("? is this a question #meta", EntryKind::Question),
        ("", EntryKind::Thought),
    ];
    for &(text, want) in cases {
        assert_eq!(heuristic_kind(text), want, "{text:?}");
    }
}

fn min_time(f: impl Fn()) -> std::time::Duration {
    (0..3)
        .map(|_| {
            let t = std::time::Instant::now();
            f();
            t.elapsed()
        })
        .min()
        .unwrap_or_default()
}

/// `parse_capture` runs on every CaptureBar keystroke (§1 F1): unmatched opening quotes of every style, quotations
/// next to tags, and long attribution lines all keep it linear (4x the input must not cost ~16x the time).
#[test]
fn capture_scales_linearly() {
    let units = [
        "“x said ",
        "„x said ",
        "«x said ",
        "‘x said ",
        "\"x\" said #t ",
        "“x” — Seneca ",
    ];
    for unit in units {
        let small = unit.repeat(1_500);
        let large = unit.repeat(6_000);
        let t_small = min_time(|| {
            let _ = heuristic_kind(&small);
        });
        let t_large = min_time(|| {
            let _ = heuristic_kind(&large);
        });
        let ratio = t_large.as_secs_f64() / t_small.as_secs_f64().max(1e-6);
        assert!(
            ratio < 9.0,
            "{unit:?}: 4x input took {ratio:.1}x as long ({t_small:?} -> {t_large:?})"
        );
    }
}

fn capture_text() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            Just("“".to_owned()),
            Just("”".to_owned()),
            Just("\"".to_owned()),
            Just("‘".to_owned()),
            Just("’".to_owned()),
            Just("„".to_owned()),
            Just("«".to_owned()),
            Just("»".to_owned()),
            Just(" — ".to_owned()),
            Just(" -- ".to_owned()),
            Just(" - ".to_owned()),
            Just("~".to_owned()),
            Just("\n".to_owned()),
            Just("#".to_owned()),
            Just("#private".to_owned()),
            Just("?".to_owned()),
            Just("!".to_owned()),
            Just(">".to_owned()),
            Just(", ".to_owned()),
            Just("(".to_owned()),
            Just(")".to_owned()),
            Just("p. 12".to_owned()),
            "[A-Z][a-zé]{0,7}",
            "[a-zß-]{1,8}",
            " {1,2}",
            ".{1,3}",
        ],
        0..24,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1024))]

    #[test]
    fn parse_capture_keeps_text_and_valid_spans(raw in capture_text()) {
        let p = parse_capture(&raw);
        prop_assert_eq!(&p.text, &raw);
        if let Some(q) = &p.quote_span {
            prop_assert!(q.start <= q.end && q.end <= raw.len());
            prop_assert!(raw.is_char_boundary(q.start) && raw.is_char_boundary(q.end));
            prop_assert!(p.author.is_some());
        }
        let mut last = 0;
        for chip in &p.chips {
            prop_assert!(chip.span.start < chip.span.end && chip.span.end <= raw.len(), "{:?}", chip);
            prop_assert!(raw.is_char_boundary(chip.span.start) && raw.is_char_boundary(chip.span.end));
            prop_assert!(chip.span.start >= last, "chips are ordered: {:?}", p.chips);
            last = chip.span.start;
            prop_assert!(!chip.label.is_empty());
        }
        let tag_chips = p.chips.iter().filter(|c| c.kind == ChipKind::Tag).count();
        prop_assert!(tag_chips >= p.tags.len());
        prop_assert_eq!(p.private, p.chips.iter().any(|c| c.kind == ChipKind::Private));
        for t in &p.tags {
            prop_assert!(!t.is_empty() && t != "private");
            prop_assert_eq!(t.to_lowercase(), t.clone());
        }
        let _ = heuristic_kind(&raw);
    }

    #[test]
    fn normalize_for_dupe_is_idempotent(raw in capture_text()) {
        let once = normalize_for_dupe(&raw);
        prop_assert_eq!(normalize_for_dupe(&once), once.clone());
        prop_assert!(!once.starts_with(' ') && !once.ends_with(' ') && !once.contains("  "));
    }

    #[test]
    fn normalize_for_dupe_ignores_case_and_quote_style(words in prop::collection::vec("[a-zA-Z]{1,8}", 1..6)) {
        let plain = words.join(" ");
        let quoted = format!("“{}”", plain.to_uppercase());
        prop_assert_eq!(normalize_for_dupe(&plain), normalize_for_dupe(&quoted));
    }
}
