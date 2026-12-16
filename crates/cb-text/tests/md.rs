//! Markdown helpers (§4.2, §13 `text`): `md::entry_links`, `md::counts` against a reference on 10 documents,
//! `md::list_continuation` table, plus outline, paragraphs, citation keys and markup stripping.

use cb_text::md::{
    Counts, Heading, ListContinuation, cite_keys, counts, entry_links, list_continuation, outline,
    paragraph_at, paragraphs, strip_markup,
};
use cb_types::EntryId;
use proptest::prelude::*;

const ID1: &str = "0190f5c2-7b1e-7c3a-9d2e-1f2a3b4c5d6e";
const ID2: &str = "0190f5c2-7b1e-7c3a-9d2e-000000000002";
const ID3: &str = "0190f5c2-7b1e-7c3a-9d2e-000000000003";
const ID4: &str = "0190f5c2-7b1e-7c3a-9d2e-000000000004";

fn id(s: &str) -> EntryId {
    s.parse().expect("uuid")
}

/// The byte range of the first occurrence of `needle` in `hay`.
fn range_of(hay: &str, needle: &str) -> std::ops::Range<usize> {
    let start = hay.find(needle).expect("needle present");
    start..start + needle.len()
}

// -------------------------------------------------------------------------------------------------------------------
// entry_links
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn entry_links_inline_reference_and_autolink() {
    let text = format!(
        "See [Seneca *on* time](cb://entry/{ID1}) and [other][ref].\n\n\
         [ref]: cb://entry/{ID2}\n\n\
         `[code](cb://entry/{ID3})`\n\n\
         <cb://entry/{ID4}>\n\n\
         [web](https://example.com) [bad](cb://entry/nope) [doc](cb://doc/{ID1}) ![img](cb://entry/{ID3})\n\n\
         ```\n[fenced](cb://entry/{ID3})\n```\n"
    );
    let links = entry_links(&text);
    let want = vec![
        (
            id(ID1),
            range_of(&text, &format!("[Seneca *on* time](cb://entry/{ID1})")),
        ),
        (id(ID2), range_of(&text, "[other][ref]")),
        (id(ID4), range_of(&text, &format!("<cb://entry/{ID4}>"))),
    ];
    assert_eq!(links, want);
}

#[test]
fn entry_links_accept_titles_brackets_and_case() {
    let text = format!(
        "[a](cb://entry/{ID1} \"title\") [b](<cb://entry/{ID2}>) [c](CB://ENTRY/{ID3}?from=essay#p2) [d](cb://entry/{ID4}/)"
    );
    let ids: Vec<EntryId> = entry_links(&text).into_iter().map(|(i, _)| i).collect();
    assert_eq!(ids, vec![id(ID1), id(ID2), id(ID3), id(ID4)]);
    assert!(entry_links("no links at all").is_empty());
    assert!(entry_links("").is_empty());
}

#[test]
fn entry_link_ranges_slice_the_link() {
    let text = format!("Intro — “quoted” [Sénèque](cb://entry/{ID1}) end");
    let links = entry_links(&text);
    assert_eq!(links.len(), 1);
    assert_eq!(
        &text[links[0].1.clone()],
        format!("[Sénèque](cb://entry/{ID1})")
    );
}

// -------------------------------------------------------------------------------------------------------------------
// counts
// -------------------------------------------------------------------------------------------------------------------

/// Reference counts, computed from a hand-made plain-text version of each document by a separate Python counter
/// (blocks joined by a blank line; words = whitespace- or em-dash-separated tokens with a letter or digit; chars
/// without line breaks; reading time = ceil(words / 238)). The plain-text versions follow CommonMark by hand (no
/// Markdown tool such as pandoc was available), so they check the counting, not pulldown-cmark itself.
///
/// 11 and 12 open with a `---` rule that is not front matter (an epigraph closed by a setext underline, and a
/// `Note:` line followed by prose): their text must be counted.
#[test]
fn counts_match_reference_on_ten_documents() {
    let docs: [(&str, &str, Counts); 12] = [
        (
            "01-plain",
            include_str!("fixtures/counts/01-plain.md"),
            c(27, 159, 2, 1),
        ),
        (
            "02-headings",
            include_str!("fixtures/counts/02-headings.md"),
            c(23, 109, 6, 1),
        ),
        (
            "03-lists",
            include_str!("fixtures/counts/03-lists.md"),
            c(15, 95, 9, 1),
        ),
        (
            "04-code",
            include_str!("fixtures/counts/04-code.md"),
            c(10, 51, 2, 1),
        ),
        (
            "05-links",
            include_str!("fixtures/counts/05-links.md"),
            c(12, 63, 3, 1),
        ),
        (
            "06-citations",
            include_str!("fixtures/counts/06-citations.md"),
            c(21, 129, 3, 1),
        ),
        (
            "07-frontmatter",
            include_str!("fixtures/counts/07-frontmatter.md"),
            c(16, 83, 2, 1),
        ),
        (
            "08-table-html",
            include_str!("fixtures/counts/08-table-html.md"),
            c(11, 65, 4, 1),
        ),
        (
            "09-dashes-unicode",
            include_str!("fixtures/counts/09-dashes-unicode.md"),
            c(27, 145, 2, 1),
        ),
        (
            "10-long",
            include_str!("fixtures/counts/10-long.md"),
            c(273, 1359, 7, 2),
        ),
        (
            "11-leading-rule",
            include_str!("fixtures/counts/11-leading-rule.md"),
            c(18, 103, 4, 1),
        ),
        (
            "12-not-front-matter",
            include_str!("fixtures/counts/12-not-front-matter.md"),
            c(19, 88, 3, 1),
        ),
    ];
    for (name, text, want) in docs {
        assert_eq!(
            counts(text),
            want,
            "{name}: stripped to {:?}",
            strip_markup(text)
        );
    }
}

const fn c(words: u32, chars: u32, paragraphs: u32, reading_minutes: u32) -> Counts {
    Counts {
        words,
        chars,
        paragraphs,
        reading_minutes,
    }
}

#[test]
fn counts_of_empty_documents() {
    assert_eq!(counts(""), Counts::default());
    assert_eq!(counts("   \n\n\t\n"), Counts::default());
    assert_eq!(counts("```\ncode only\n```\n"), Counts::default());
    assert_eq!(counts("—"), c(0, 1, 0, 0));
    assert_eq!(counts("one"), c(1, 3, 1, 1));
}

#[test]
fn reading_time_rounds_up() {
    let words = |n: usize| vec!["word"; n].join(" ");
    assert_eq!(counts(&words(238)).reading_minutes, 1);
    assert_eq!(counts(&words(239)).reading_minutes, 2);
    assert_eq!(counts(&words(476)).reading_minutes, 2);
    assert_eq!(counts(&words(1284)).reading_minutes, 6);
}

// -------------------------------------------------------------------------------------------------------------------
// strip_markup
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn strip_markup_keeps_prose_only() {
    let text = format!(
        "---\ntitle: Meta\n---\n\n\
         # On *Idleness*\n\n\
         Montaigne kept a **commonplace** book [@montaigne-essays-1]. See [the essay](cb://entry/{ID1})\n\
         and <https://example.com>.\n\n\
         > A quoted line\n> continues here.\n\n\
         - one\n- two `code`\n- [ ] task item\n\n\
         ```rust\nfn hidden() {{}}\n```\n\n\
         | A | B |\n|---|---|\n| 1 | 2 |\n\n\
         Text with a footnote[^1] and ![an image](x.png) and <span>html</span>.\n\n\
         [^1]: The note.\n"
    );
    assert_eq!(
        strip_markup(&text),
        "On Idleness\n\n\
         Montaigne kept a commonplace book. See the essay and.\n\n\
         A quoted line continues here.\n\n\
         one\n\ntwo code\n\ntask item\n\n\
         A B\n\n1 2\n\n\
         Text with a footnote and and html.\n\n\
         The note."
    );
}

#[test]
fn strip_markup_hard_breaks_and_escapes() {
    assert_eq!(
        strip_markup("line one  \nline two\\\nthree"),
        "line one\nline two\nthree"
    );
    assert_eq!(
        strip_markup("a \\*literal\\* star &amp; entity"),
        "a *literal* star & entity"
    );
    assert_eq!(
        strip_markup("cite at start [@a] then words"),
        "cite at start then words"
    );
    assert_eq!(strip_markup("[@a] leads"), "leads");
    assert_eq!(strip_markup("`[@not-a-cite]` stays"), "[@not-a-cite] stays");
}

#[test]
fn front_matter_needs_yaml_shape() {
    // Front matter: removed from the text, the outline and citations.
    for doc in [
        "---\ntitle: On Leisure\ntags: [idleness]\n---\n\n# H\n\nBody\n",
        "---\ntitle: x\ntags:\n  - a\n  - b\n# a comment\n...\n\n# H\n\nBody",
        "---  \r\ntitle: x\r\nlist:\r\n- a\r\n---\r\n\r\n# H\r\n\r\nBody\r\n",
        "---\n_key: [@not-a-cite]\n---\n# H\nBody",
    ] {
        assert_eq!(strip_markup(doc), "H\n\nBody", "{doc:?}");
        assert_eq!(outline(doc).len(), 1, "{doc:?}");
        assert!(cite_keys(doc).is_empty(), "{doc:?}");
    }
    // Not front matter: the text after the opening rule is prose.
    for (doc, kept) in [
        (
            "---\nThe essay opens here.\n\nSecond paragraph.\n\n---\n\nEnd.",
            "The essay opens here.",
        ),
        ("---\nAn epigraph.\n---\n\nBody.", "An epigraph."),
        ("---\ntitle: x\n\nmore: y\n---\n\nBody.", "title: x"),
        (
            "---\nNote: a draft.\nStill prose.\n---\n\nBody.",
            "Still prose.",
        ),
        ("---\ntitle: never closed\n\nBody.", "title: never closed"),
        ("--- \ntitle:x\n---\n\nBody.", "title:x"),
        ("\n---\ntitle: x\n---\n\nBody.", "title: x"),
        ("----\ntitle: x\n----\n\nBody.", "title: x"),
    ] {
        let plain = strip_markup(doc);
        assert!(plain.contains(kept), "{doc:?} stripped to {plain:?}");
        assert!(plain.contains("Body.") || plain.contains("End."), "{doc:?}");
    }
    // Offsets after front matter still index the whole document.
    let doc = "---\ntitle: x\n---\n\n## Second [@k]\n";
    assert_eq!(
        outline(doc)[0].offset,
        doc.find("## Second").expect("present")
    );
    assert_eq!(
        cite_keys(doc),
        vec![("k".to_owned(), range_of(doc, "[@k]"))]
    );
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

/// Citation and code-span lookups are binary searches, so many citations do not make stripping quadratic.
#[test]
fn many_citations_scale_linearly() {
    for unit in ["[@k] ", "`c` [x @y] "] {
        let small = unit.repeat(2_000);
        let large = unit.repeat(8_000);
        let t_small = min_time(|| {
            let _ = counts(&small);
        });
        let t_large = min_time(|| {
            let _ = counts(&large);
        });
        let ratio = t_large.as_secs_f64() / t_small.as_secs_f64().max(1e-6);
        assert!(
            ratio < 9.0,
            "{unit:?}: 4x input took {ratio:.1}x as long ({t_small:?} -> {t_large:?})"
        );
    }
}

// -------------------------------------------------------------------------------------------------------------------
// cite_keys
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn cite_keys_table() {
    let text = "As noted [@seneca-letters-13] and [see @doe99, p. 33; -@smith04]. Not [@link](http://x). \
                `[@code]` mail [me@x.com] \\[@escaped] [@{Some Key}] [@trailing.] [@a; no key here] ![@img]\n\n\
                [@def]: http://example.com\n\n```\n[@fenced]\n```\n";
    let got: Vec<(String, &str)> = cite_keys(text)
        .into_iter()
        .map(|(k, r)| (k, &text[r]))
        .collect();
    let want: Vec<(String, &str)> = vec![
        ("seneca-letters-13".into(), "[@seneca-letters-13]"),
        ("doe99".into(), "[see @doe99, p. 33; -@smith04]"),
        ("smith04".into(), "[see @doe99, p. 33; -@smith04]"),
        ("Some Key".into(), "[@{Some Key}]"),
        ("trailing".into(), "[@trailing.]"),
    ];
    assert_eq!(got, want);
}

#[test]
fn cite_keys_span_soft_breaks_but_not_paragraphs() {
    let text = "[see\n@multi-line] and [@broken\n\nacross]";
    let keys: Vec<String> = cite_keys(text).into_iter().map(|(k, _)| k).collect();
    assert_eq!(keys, vec!["multi-line"]);
}

// -------------------------------------------------------------------------------------------------------------------
// outline
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn outline_lists_top_level_headings() {
    let text = "---\ntitle: Not a heading\n---\n\n# On Idleness\n\nText with *emphasis*.\n\n\
                ## The *Habit* of `Rest`\n\nSetext Heading\n==============\n\n> # Quoted heading\n\n\
                - # list heading\n\n```\n# not a heading in code\n```\n\n   ### Last ###\n";
    let want = vec![
        Heading {
            level: 1,
            text: "On Idleness".into(),
            offset: text.find("# On Idleness").expect("present"),
        },
        Heading {
            level: 2,
            text: "The Habit of Rest".into(),
            offset: text.find("## The").expect("present"),
        },
        Heading {
            level: 1,
            text: "Setext Heading".into(),
            offset: text.find("Setext Heading").expect("present"),
        },
        Heading {
            level: 3,
            text: "Last".into(),
            offset: text.find("   ### Last").expect("present"),
        },
    ];
    assert_eq!(outline(text), want);
    assert!(outline("").is_empty());
    assert!(outline("no headings\n\nhere").is_empty());
}

// -------------------------------------------------------------------------------------------------------------------
// paragraphs
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn paragraphs_are_blank_line_bounded() {
    let text = "First line\nsecond line\n\n  \nThird\r\n\r\nFourth é\n";
    let got: Vec<&str> = paragraphs(text).into_iter().map(|r| &text[r]).collect();
    assert_eq!(got, vec!["First line\nsecond line", "Third", "Fourth é"]);
    assert!(paragraphs("").is_empty());
    assert!(paragraphs("\n\n \n").is_empty());
    assert_eq!(paragraphs("x"), vec![0..1]);
}

#[test]
fn paragraph_at_table() {
    let text = "First line\nsecond line\n\n  \nThird\r\n\r\nFourth é";
    let p = |o: usize| &text[paragraph_at(text, o)];
    assert_eq!(p(0), "First line\nsecond line");
    assert_eq!(p(10), "First line\nsecond line", "on the line break");
    assert_eq!(p(15), "First line\nsecond line");
    assert_eq!(p(text.find("Third").expect("present") + 2), "Third");
    assert_eq!(
        p(text.find("Third").expect("present") + 5),
        "Third",
        "on the \\r"
    );
    assert_eq!(p(text.len()), "Fourth é");
    assert_eq!(p(text.len() + 10), "Fourth é", "clamped");
    assert_eq!(p(text.len() - 1), "Fourth é", "inside a multibyte char");
    let blank = text.find("\n  \n").expect("present") + 2;
    assert_eq!(paragraph_at(text, blank), blank..blank);
    assert_eq!(paragraph_at("", 0), 0..0);
    assert_eq!(paragraph_at("a\n", 2), 2..2);
}

// -------------------------------------------------------------------------------------------------------------------
// list_continuation
// -------------------------------------------------------------------------------------------------------------------

#[test]
fn list_continuation_table() {
    use ListContinuation::{Continue, EndList};
    let cont = |s: &str| Some(Continue(s.to_owned()));
    #[rustfmt::skip]
    let cases: &[(&str, Option<ListContinuation>)] = &[
        // Bullets.
        ("- item", cont("- ")),
        ("* item", cont("* ")),
        ("+ item", cont("+ ")),
        ("  - nested", cont("  - ")),
        ("\t- tabbed", cont("\t- ")),
        ("-   wide", cont("-   ")),
        ("-      very wide", cont("- ")),
        ("- item\n", cont("- ")),
        ("- item\r\n", cont("- ")),
        // Numbers are incremented.
        ("1. one", cont("2. ")),
        ("3) three", cont("4) ")),
        ("9. nine", cont("10. ")),
        ("09. padded", cont("10. ")),
        ("007. bond", cont("008. ")),
        ("99. x", cont("100. ")),
        ("   12. indented", cont("   13. ")),
        // Task boxes continue unchecked.
        ("- [ ] task", cont("- [ ] ")),
        ("- [x] done", cont("- [ ] ")),
        ("* [X] Done", cont("* [ ] ")),
        ("1. [x] first", cont("2. [ ] ")),
        ("- [ ]task", cont("- ")),
        // Block quotes carry over.
        ("> - quoted", cont("> - ")),
        ("> 1. quoted", cont("> 2. ")),
        ("> > * deep", cont("> > * ")),
        // Empty items end the list.
        ("- ", Some(EndList { marker: 0..2 })),
        ("-   ", Some(EndList { marker: 0..4 })),
        ("  - ", Some(EndList { marker: 0..4 })),
        ("3. ", Some(EndList { marker: 0..3 })),
        ("10) ", Some(EndList { marker: 0..4 })),
        ("- [ ] ", Some(EndList { marker: 0..6 })),
        ("- [x]", Some(EndList { marker: 0..5 })),
        ("> - ", Some(EndList { marker: 2..4 })),
        ("- \r\n", Some(EndList { marker: 0..2 })),
        // Not list items.
        ("", None),
        ("plain text", None),
        ("-", None),
        ("1.", None),
        ("-item", None),
        ("1.5 million", None),
        ("---", None),
        ("* * *", None),
        ("- - -", None),
        ("**bold**", None),
        ("> quote only", None),
        ("#tag", None),
        ("1234567890. too many digits", None),
        ("a. letters are not numbers", None),
    ];
    for (line, want) in cases {
        assert_eq!(&list_continuation(line), want, "{line:?}");
    }
}

// -------------------------------------------------------------------------------------------------------------------
// Properties
// -------------------------------------------------------------------------------------------------------------------

fn markdownish() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            Just("\n".to_owned()),
            Just("\n\n".to_owned()),
            Just("\r\n".to_owned()),
            Just("# ".to_owned()),
            Just("- ".to_owned()),
            Just("> ".to_owned()),
            Just("```".to_owned()),
            Just("[@key]".to_owned()),
            Just("[x](cb://entry/0190f5c2-7b1e-7c3a-9d2e-1f2a3b4c5d6e)".to_owned()),
            Just("**".to_owned()),
            Just("`".to_owned()),
            Just("—".to_owned()),
            "[a-zé ]{1,8}",
            ".{1,4}",
        ],
        0..30,
    )
    .prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn paragraphs_agree_with_paragraph_at(text in markdownish()) {
        let paras = paragraphs(&text);
        let mut last_end = 0;
        for p in &paras {
            prop_assert!(p.start < p.end && p.end <= text.len());
            prop_assert!(p.start >= last_end);
            last_end = p.end;
            prop_assert_eq!(paragraph_at(&text, p.start), p.clone());
            prop_assert_eq!(paragraph_at(&text, p.end - 1), p.clone());
        }
        for offset in 0..=text.len() + 1 {
            let r = paragraph_at(&text, offset);
            prop_assert!(r.start <= r.end && r.end <= text.len());
            prop_assert!(text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
            prop_assert!(r.is_empty() || paras.contains(&r));
        }
    }

    #[test]
    fn markdown_helpers_never_panic_and_ranges_are_valid(text in markdownish()) {
        for h in outline(&text) {
            prop_assert!(h.offset <= text.len() && text.is_char_boundary(h.offset));
            prop_assert!((1..=6).contains(&h.level));
        }
        for (_, r) in cite_keys(&text) {
            prop_assert!(r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
            prop_assert!(text[r].starts_with('['));
        }
        for (_, r) in entry_links(&text) {
            prop_assert!(r.end <= text.len() && text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        }
        let plain = strip_markup(&text);
        prop_assert!(!plain.contains('\0'));
        let c = counts(&text);
        prop_assert!(c.paragraphs <= c.words);
        for line in text.lines() {
            if let Some(ListContinuation::EndList { marker }) = list_continuation(line) {
                prop_assert!(marker.end <= line.len() && line.is_char_boundary(marker.start));
            }
        }
    }
}
