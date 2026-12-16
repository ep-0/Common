//! The capture grammar against a corpus of realistic notes (§13 `text`; at least 40): the grammar never alters the
//! text, and recognizes kind markers, quotations with attributions in several quote and dash styles, tags and
//! `#private`. The notes were written for this test (not harvested from users); the second half of the corpus is
//! adversarial: prose after dashes, lowercase continuations, quotations in mid-sentence, `#private` inside quotes.

use cb_text::capture::{ChipKind, heuristic_kind, parse_capture};
use cb_types::EntryKind;

/// One corpus note and what the grammar must find in it.
struct Note {
    raw: &'static str,
    kind: Option<EntryKind>,
    quote: Option<&'static str>,
    author: Option<&'static str>,
    work: Option<&'static str>,
    locator: Option<&'static str>,
    tags: &'static [&'static str],
    private: bool,
    /// What the local heuristics say (the grammar's kind when it has one).
    heuristic: EntryKind,
}

const fn note(raw: &'static str) -> Note {
    Note {
        raw,
        kind: None,
        quote: None,
        author: None,
        work: None,
        locator: None,
        tags: &[],
        private: false,
        heuristic: EntryKind::Thought,
    }
}

use EntryKind::{Excerpt, Observation, Question, Quote, Reference, Thought};

fn corpus() -> Vec<Note> {
    vec![
        Note {
            kind: Some(Quote),
            quote: Some("We suffer more in imagination than in reality."),
            author: Some("Seneca"),
            work: Some("Letters"),
            locator: Some("13"),
            tags: &["fear", "stoicism"],
            heuristic: Quote,
            ..note(
                r#""We suffer more in imagination than in reality." - Seneca, Letters 13 #fear #stoicism"#,
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("The unexamined life is not worth living."),
            author: Some("Socrates"),
            heuristic: Quote,
            ..note("“The unexamined life is not worth living.” — Socrates")
        },
        Note {
            kind: Some(Quote),
            quote: Some("It’s not that I’m so smart, it’s just that I stay with problems longer."),
            author: Some("Albert Einstein"),
            tags: &["persistence"],
            heuristic: Quote,
            ..note(
                "‘It’s not that I’m so smart, it’s just that I stay with problems longer.’ — Albert Einstein #persistence",
            )
        },
        Note {
            kind: Some(Question),
            tags: &["writing"],
            heuristic: Question,
            ..note("? why do I only write well after midnight #writing")
        },
        Note {
            kind: Some(Observation),
            heuristic: Observation,
            ..note(
                "! the café on Rue Mouffetard opens at 6 and the regulars all bring their own cups",
            )
        },
        Note {
            kind: Some(Excerpt),
            tags: &["montaigne"],
            heuristic: Excerpt,
            ..note("> Every man has within himself the entire human condition. #montaigne")
        },
        Note {
            tags: &["procrastination", "fear"],
            ..note(
                "Maybe procrastination is a form of fear dressed up as perfectionism. #procrastination #fear",
            )
        },
        Note {
            private: true,
            ..note(
                "#private I keep rereading the letter from my father and still don't know what to say",
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("The map is not the territory."),
            author: Some("Alfred Korzybski"),
            work: Some("Science and Sanity"),
            locator: Some("p. 58"),
            heuristic: Quote,
            ..note(
                r#""The map is not the territory." -- Alfred Korzybski, Science and Sanity, p. 58"#,
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("Hell is other people."),
            author: Some("Sartre"),
            work: Some("No Exit"),
            heuristic: Quote,
            ..note("“Hell is other people.” ~ Sartre, No Exit")
        },
        Note {
            kind: Some(Quote),
            quote: Some("Whereof one cannot speak, thereof one must be silent."),
            author: Some("Wittgenstein"),
            work: Some("Tractatus"),
            locator: Some("7"),
            heuristic: Quote,
            ..note(
                r#""Whereof one cannot speak, thereof one must be silent." — Wittgenstein, Tractatus 7"#,
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some(
                "You could leave life right now. Let that determine what you do and say and think.",
            ),
            author: Some("Marcus Aurelius"),
            work: Some("Meditations"),
            locator: Some("Book 2"),
            heuristic: Quote,
            ..note(
                "“You could leave life right now. Let that determine what you do and say and think.” — Marcus Aurelius, Meditations Book 2",
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("Der Mensch ist etwas, das überwunden werden soll."),
            author: Some("Nietzsche"),
            work: Some("Also sprach Zarathustra"),
            tags: &["übermensch"],
            heuristic: Quote,
            ..note(
                "„Der Mensch ist etwas, das überwunden werden soll.“ — Nietzsche, Also sprach Zarathustra #Übermensch",
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("L’enfer, c’est les autres."),
            author: Some("Jean-Paul Sartre"),
            work: Some("Huis clos"),
            heuristic: Quote,
            ..note("« L’enfer, c’est les autres. » — Jean-Paul Sartre, Huis clos")
        },
        Note {
            kind: Some(Quote),
            quote: Some(
                "Not everything that is faced can be changed, but nothing can be changed until it is faced.",
            ),
            author: Some("James Baldwin"),
            work: Some("As Much Truth As One Can Bear"),
            heuristic: Quote,
            ..note(
                r#""Not everything that is faced can be changed, but nothing can be changed until it is faced." — James Baldwin (As Much Truth As One Can Bear)"#,
            )
        },
        Note {
            kind: Some(Question),
            tags: &["boredom", "freedom"],
            heuristic: Question,
            ..note("? is boredom the price of freedom, or its precondition? #boredom #freedom")
        },
        Note {
            kind: Some(Observation),
            heuristic: Observation,
            ..note("!noticed that the library's quiet room is louder than the café")
        },
        Note {
            kind: Some(Excerpt),
            quote: Some("The best way out is always through."),
            author: Some("Robert Frost"),
            work: Some("A Servant to Servants"),
            heuristic: Excerpt,
            ..note(
                r#">"The best way out is always through." — Robert Frost, A Servant to Servants"#,
            )
        },
        Note {
            tags: &["commonplace", "memory"],
            ..note(
                "the line between a thought and a quote is whether you remember where you got it #commonplace #memory",
            )
        },
        Note {
            tags: &["montaigne", "idleness"],
            heuristic: Reference,
            ..note(
                r#"Read Montaigne's "Of Idleness" again — it's about exactly this #montaigne #idleness"#,
            )
        },
        Note {
            ..note(r#"He said "stop" - and then he left."#)
        },
        Note {
            kind: Some(Quote),
            quote: Some("Simplicity is the ultimate sophistication."),
            author: Some("Leonardo da Vinci"),
            heuristic: Quote,
            ..note("\"Simplicity is the ultimate sophistication.\"\n— Leonardo da Vinci")
        },
        Note {
            heuristic: Quote,
            ..note("\"I am not a list item\"\n- just a note about it")
        },
        Note {
            kind: Some(Quote),
            quote: Some("The obstacle is the way."),
            author: Some("Ryan Holiday"),
            tags: &["stoicism"],
            heuristic: Quote,
            ..note("“The obstacle is the way.” — Ryan Holiday #stoicism #Stoicism")
        },
        Note {
            tags: &["reading-group"],
            ..note("email me at foo@example.com about the #reading-group schedule")
        },
        Note {
            tags: &["rust-lang"],
            ..note("C# is not a tag, but #rust-lang is")
        },
        Note {
            heuristic: Reference,
            ..note("see https://example.com/page#section for details")
        },
        Note {
            tags: &["deadline"],
            ..note("#1 priority this week: finish the essay #deadline")
        },
        Note {
            kind: Some(Quote),
            quote: Some("What we know is a drop, what we don't know is an ocean."),
            author: Some("Isaac Newton"),
            tags: &["misattributed"],
            private: true,
            heuristic: Quote,
            ..note(
                r#""What we know is a drop, what we don't know is an ocean." — Isaac Newton #misattributed #PRIVATE"#,
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("Tis better to have loved and lost than never to have loved at all."),
            author: Some("Alfred Lord Tennyson"),
            work: Some("In Memoriam"),
            heuristic: Quote,
            ..note(
                "‘Tis better to have loved and lost than never to have loved at all.’ — Alfred Lord Tennyson, In Memoriam",
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("Ask yourself whether you are happy, and you cease to be so."),
            author: Some("John Stuart Mill"),
            work: Some("Autobiography"),
            locator: Some("ch. 5"),
            heuristic: Quote,
            ..note(
                r#""Ask yourself whether you are happy, and you cease to be so." — John Stuart Mill, Autobiography, ch. 5"#,
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("Writing is thinking."),
            author: Some("David McCullough"),
            tags: &["writing", "thinking"],
            private: true,
            heuristic: Quote,
            ..note("“Writing is thinking.” — David McCullough #writing #thinking #private")
        },
        Note {
            kind: Some(Question),
            heuristic: Question,
            ..note("   ? leading spaces before the marker still count")
        },
        Note {
            heuristic: Question,
            ..note("Questions I keep returning to:\n- what is a good life?\n- who decides?")
        },
        Note {
            kind: Some(Quote),
            quote: Some("Le cœur a ses raisons que la raison ne connaît point."),
            author: Some("Pascal"),
            work: Some("Pensées"),
            locator: Some("277"),
            tags: &["pascal"],
            heuristic: Quote,
            ..note(
                r#""Le cœur a ses raisons que la raison ne connaît point." — Pascal, Pensées 277 #pascal"#,
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("El que lee mucho y anda mucho, ve mucho y sabe mucho."),
            author: Some("Cervantes"),
            work: Some("Don Quijote"),
            locator: Some("II.25"),
            heuristic: Quote,
            ..note(
                "“El que lee mucho y anda mucho, ve mucho y sabe mucho.” — Cervantes, Don Quijote, II.25",
            )
        },
        Note {
            kind: Some(Quote),
            quote: Some("Amor fati"),
            author: Some("Nietzsche"),
            heuristic: Quote,
            ..note(r#""Amor fati" — Nietzsche"#)
        },
        Note {
            tags: &["talent"],
            ..note(
                r#"I disagree with the idea that "talent is overrated" — Colvin's argument ignores luck #talent"#,
            )
        },
        Note {
            tags: &["filosofía"],
            heuristic: Question,
            ..note("¿Qué es la felicidad? #filosofía")
        },
        Note {
            kind: Some(Quote),
            quote: Some("Simplicity is prerequisite for reliability."),
            author: Some("Edsger W. Dijkstra"),
            work: Some("EWD"),
            locator: Some("498"),
            heuristic: Quote,
            ..note("“Simplicity is prerequisite for reliability.”\r\n— Edsger W. Dijkstra, EWD 498")
        },
        Note {
            tags: &["work"],
            heuristic: Quote,
            ..note(r#""Done is better than perfect." #work"#)
        },
        Note {
            kind: Some(Quote),
            quote: Some("Festina lente."),
            author: Some("Augustus"),
            tags: &["latin", "make-haste-slowly"],
            heuristic: Quote,
            ..note(r#""Festina lente." — Augustus #latin #make-haste-slowly"#)
        },
        Note {
            tags: &["essays"],
            heuristic: Thought,
            ..note("I write to find out what I think, not to report what I already know. #essays")
        },
        // Adversarial and negative notes (added after review): prose after a dash is never a user-stated author,
        // even when the quotation opens the capture, and `#private` counts inside quotes too.
        Note {
            heuristic: Quote,
            ..note(r#""Be here now" - a phrase I keep coming back to"#)
        },
        Note {
            heuristic: Quote,
            ..note(r#""Done is better than perfect" -- not sure I agree"#)
        },
        Note {
            tags: &["work"],
            heuristic: Quote,
            ..note(r#""Ship it" ~ maybe tomorrow #work"#)
        },
        Note {
            heuristic: Quote,
            ..note("“Memento mori” — reminder to self, every morning")
        },
        Note {
            ..note(r#""stop" - and then he left"#)
        },
        Note {
            kind: Some(Question),
            heuristic: Question,
            ..note(r#"? "why" - asked myself again"#)
        },
        Note {
            heuristic: Quote,
            ..note(r#""Not all who wander are lost" - Me, probably"#)
        },
        Note {
            heuristic: Quote,
            ..note("„Alles hat ein Ende“ — Ich weiß nicht mehr, wer")
        },
        Note {
            heuristic: Quote,
            ..note(r#""I have a dream" - still gives me chills"#)
        },
        Note {
            ..note(r#"My friend calls it "the long middle" — Pressfield's term, I think"#)
        },
        Note {
            private: true,
            heuristic: Quote,
            ..note("“Note to self #private”")
        },
        Note {
            // The inch mark closes the curly quotation, so the heuristics read a quotation here.
            private: true,
            heuristic: Quote,
            ..note("“Vinyl is back #private and 12\" records sell")
        },
        // Lenient attributions that do start with a name, and names with stopword-like given names.
        Note {
            kind: Some(Quote),
            quote: Some("Fall seven times, stand up eight."),
            author: Some("Japanese proverb"),
            heuristic: Quote,
            ..note("“Fall seven times, stand up eight.” — Japanese proverb")
        },
        Note {
            kind: Some(Quote),
            quote: Some("We are what we repeatedly do."),
            author: Some("Will Durant"),
            work: Some("The Story of Philosophy"),
            heuristic: Quote,
            ..note("“We are what we repeatedly do.” — Will Durant, The Story of Philosophy")
        },
        Note {
            kind: Some(Quote),
            quote: Some("Carpe diem"),
            author: Some("Horace"),
            work: Some("Odes"),
            locator: Some("I.11"),
            heuristic: Quote,
            ..note(r#""Carpe diem" - Horace, Odes I.11"#)
        },
        Note {
            kind: Some(Quote),
            quote: Some("Ever tried. Ever failed."),
            author: Some("Samuel Beckett"),
            work: Some("Worstward Ho"),
            heuristic: Quote,
            ..note(r#"He kept repeating "Ever tried. Ever failed." — Samuel Beckett, Worstward Ho"#)
        },
    ]
}

#[test]
fn corpus_has_at_least_forty_notes() {
    assert!(corpus().len() >= 40);
}

#[test]
fn parse_never_alters_text() {
    for n in corpus() {
        let p = parse_capture(n.raw);
        assert_eq!(p.text, n.raw, "text changed");
    }
}

#[test]
fn corpus_expectations() {
    for n in corpus() {
        let p = parse_capture(n.raw);
        let ctx = n.raw;
        assert_eq!(p.kind, n.kind, "kind of {ctx:?}");
        assert_eq!(
            p.quote_span.clone().map(|r| &n.raw[r]),
            n.quote,
            "quote of {ctx:?}"
        );
        assert_eq!(p.author.as_deref(), n.author, "author of {ctx:?}");
        assert_eq!(p.work.as_deref(), n.work, "work of {ctx:?}");
        assert_eq!(p.locator.as_deref(), n.locator, "locator of {ctx:?}");
        assert_eq!(p.tags, n.tags, "tags of {ctx:?}");
        assert_eq!(p.private, n.private, "private of {ctx:?}");
        assert_eq!(
            heuristic_kind(n.raw),
            n.heuristic,
            "heuristic kind of {ctx:?}"
        );
    }
}

#[test]
fn chips_match_the_parse() {
    for n in corpus() {
        let p = parse_capture(n.raw);
        let ctx = n.raw;
        let mut last = 0;
        for chip in &p.chips {
            assert!(
                chip.span.start <= chip.span.end && chip.span.end <= n.raw.len(),
                "span of {ctx:?}"
            );
            assert!(
                n.raw.is_char_boundary(chip.span.start) && n.raw.is_char_boundary(chip.span.end)
            );
            assert!(chip.span.start >= last, "chips out of order in {ctx:?}");
            last = chip.span.start;
            let covered = &n.raw[chip.span.clone()];
            match chip.kind {
                ChipKind::Tag => {
                    assert_eq!(chip.label.to_lowercase(), covered.to_lowercase(), "{ctx:?}")
                }
                ChipKind::Private => assert!(covered.eq_ignore_ascii_case("#private"), "{ctx:?}"),
                ChipKind::Author => assert_eq!(Some(covered), p.author.as_deref(), "{ctx:?}"),
                ChipKind::Work => assert_eq!(Some(covered), p.work.as_deref(), "{ctx:?}"),
                ChipKind::Locator => assert_eq!(Some(covered), p.locator.as_deref(), "{ctx:?}"),
                ChipKind::Kind => assert!(p.kind.is_some(), "{ctx:?}"),
            }
        }
        let count = |k: ChipKind| p.chips.iter().filter(|c| c.kind == k).count();
        assert_eq!(count(ChipKind::Tag), p.tags.len(), "{ctx:?}");
        assert_eq!(count(ChipKind::Private), usize::from(p.private), "{ctx:?}");
        assert_eq!(
            count(ChipKind::Kind),
            usize::from(p.kind.is_some()),
            "{ctx:?}"
        );
        assert_eq!(
            count(ChipKind::Author),
            usize::from(p.author.is_some()),
            "{ctx:?}"
        );
    }
}

#[test]
fn chip_labels() {
    let p = parse_capture(r#"? "Why?" — Seneca, Letters 13 #Fear #private"#);
    let labels: Vec<(&str, ChipKind)> =
        p.chips.iter().map(|c| (c.label.as_str(), c.kind)).collect();
    assert_eq!(
        labels,
        vec![
            ("Question", ChipKind::Kind),
            ("Seneca", ChipKind::Author),
            ("Letters", ChipKind::Work),
            ("13", ChipKind::Locator),
            ("#fear", ChipKind::Tag),
            ("Private", ChipKind::Private),
        ]
    );
    assert_eq!(p.kind, Some(Question), "the marker wins over the quotation");
    assert_eq!(p.author.as_deref(), Some("Seneca"));
}

#[test]
fn quote_kind_chip_spans_quote_and_dash() {
    let raw = "“Hell is other people.” — Sartre";
    let p = parse_capture(raw);
    let chip = p
        .chips
        .iter()
        .find(|c| c.kind == ChipKind::Kind)
        .map(|c| &raw[c.span.clone()]);
    assert_eq!(chip, Some("“Hell is other people.” —"));
}

#[test]
fn tags_inside_quotes_are_not_tags() {
    let p = parse_capture(r#""I love #hashtags" he said, #irony"#);
    assert_eq!(p.tags, vec!["irony"]);
}

#[test]
fn private_counts_inside_quotes_and_after_quote_marks() {
    for raw in [
        "“keep this #private” #journal",
        "\"#private\" note",
        "«#PRIVATE»",
        "(#private)",
    ] {
        let p = parse_capture(raw);
        assert!(p.private, "{raw:?}");
        assert!(!p.tags.contains(&"private".to_owned()), "{raw:?}");
    }
    // Not a marker: glued to a word, or a longer tag.
    for raw in ["foo#private", "#private-notes", "#privateer"] {
        assert!(!parse_capture(raw).private, "{raw:?}");
    }
    assert_eq!(parse_capture("#private-notes").tags, vec!["private-notes"]);
}

#[test]
fn tags_keep_combining_marks_and_are_nfc() {
    // A decomposed "café": the combining acute stays inside the tag, and the name is composed.
    let raw = "#cafe\u{301} note";
    let p = parse_capture(raw);
    assert_eq!(p.tags, vec!["caf\u{e9}"]);
    assert_eq!(&raw[p.chips[0].span.clone()], "#cafe\u{301}");
    // Composed and decomposed spellings are one tag.
    let p = parse_capture("#caf\u{e9} #CAFE\u{301}");
    assert_eq!(p.tags, vec!["caf\u{e9}"]);
    // A Devanagari virama (a combining mark that is not alphabetic) does not cut the tag.
    assert_eq!(parse_capture("#हिन्दी").tags, vec!["हिन्दी"]);
    // A trailing joiner is not part of the tag.
    assert_eq!(parse_capture("#tag\u{200D} x").tags, vec!["tag"]);
}

#[test]
fn author_rules() {
    let author = |raw: &str| parse_capture(raw).author;
    // Names with initials, particles and stopword-like given names.
    for (raw, want) in [
        ("“x y” — A. A. Milne", "A. A. Milne"),
        ("“x y” — Edsger W. Dijkstra", "Edsger W. Dijkstra"),
        ("“x y” — Simone de Beauvoir", "Simone de Beauvoir"),
        ("“x y” — de Beauvoir", "de Beauvoir"),
        ("“x y” — Jean le Rond d'Alembert", "Jean le Rond d'Alembert"),
        ("“x y” — May Sarton", "May Sarton"),
        (
            "I read “x y” — Joost van den Vondel",
            "Joost van den Vondel",
        ),
        (
            "I read “x y” — Bartolomé de las Casas",
            "Bartolomé de las Casas",
        ),
        ("“x y” — Seneca the younger", "Seneca the younger"),
        ("I read “x y” — Pliny the Elder", "Pliny the Elder"),
    ] {
        assert_eq!(author(raw).as_deref(), Some(want), "{raw:?}");
    }
    // Prose, pronouns and lowercase descriptions are not authors.
    for raw in [
        "“x y” — I",
        "“x y” — Me too",
        "“x y” — Je ne sais pas",
        "“x y” — seneca",
        "“x y” — Seneca in his letters",
        "“x y” — So true",
        "“x y” — the end",
        "“x y” — Seneca was right about this one",
        "I read “x y” — Pliny the elder",
        "I read “x y” — Not Seneca",
    ] {
        assert_eq!(author(raw), None, "{raw:?}");
    }
}

#[test]
fn long_attribution_lines_are_prose() {
    // An attribution is at most 300 bytes up to the end of the line or the first tag.
    let long = format!("“x y” — Seneca {}", "Word ".repeat(80));
    assert_eq!(parse_capture(&long).author, None);
    let tagged = format!("“x y” — Seneca #stoic {}", "and more prose ".repeat(40));
    assert_eq!(parse_capture(&tagged).author.as_deref(), Some("Seneca"));
}

#[test]
fn empty_and_whitespace_input() {
    for raw in ["", "   ", "\n", "?", "#", "\"\" — Nobody"] {
        let p = parse_capture(raw);
        assert_eq!(p.text, raw);
        assert!(p.tags.is_empty());
    }
    assert_eq!(parse_capture("?").kind, Some(Question));
    assert_eq!(
        parse_capture("\"\" — Nobody").kind,
        None,
        "an empty quotation is not a quote"
    );
}
