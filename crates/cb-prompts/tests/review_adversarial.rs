//! Adversarial review tests for cb-prompts (reviewer-added).
//!
//! Tests marked `#[ignore = "review finding ..."]` reproduce defects found in review: they assert the behaviour the
//! design requires and fail against the current code. Run them with
//! `cargo test -p cb-prompts --test review_adversarial -- --ignored`. The unmarked tests pass and pin robustness
//! properties the review checked.

use cb_prompts::dialogue::{self, GuideParts};
use cb_prompts::{EntityOut, InsightOut, QuoteOut, analyze, critic, gloss, harvest};
use cb_types::{Challenge, DialogueMode, StructuredOutput, TurnRole, Validate, ValidationCtx};

fn fatal_count(issues: &[cb_types::ValidationIssue]) -> usize {
    issues.iter().filter(|i| i.fatal).count()
}

/// §0.1 / §8.2 rule 9: the gloss must not name the author when the entry does not state one. The SYSTEM text models
/// glosses as "Suggests that…", which makes "{Name} suggests that…" the most likely way a small model names the
/// author, and the sentence-initial check only recognizes a short list of saying verbs.
#[test]
fn gloss_names_at_sentence_start_with_common_verbs_are_caught() {
    let quote = "We suffer more often in imagination than in reality.";
    let ctx = gloss::build(quote, None).ctx;
    let missed: Vec<&str> = [
        "Seneca suggests that most of our fear is imagined.",
        "Seneca implies that fear outruns the facts.",
        "Epictetus teaches that our judgments, not events, hurt us.",
        "Seneca, writing to a friend, suggests that fear outruns facts.",
        "Suggests that fear outruns facts. Seneca held that this is curable.",
    ]
    .into_iter()
    .filter(|text| {
        let mut out = gloss::Out {
            gloss: (*text).into(),
        };
        fatal_count(&out.validate(&ctx)) == 0
    })
    .collect();
    assert!(
        missed.is_empty(),
        "unstated authors slipped through the gloss validator: {missed:#?}"
    );
}

/// The other side of the same check: ordinary capitalized words that name nobody are fatal, and gloss has no
/// fallback, so after one repair the gloss stage fails outright.
#[test]
#[ignore = "review finding: gloss name check rejects capitalized common words (no fallback)"]
fn gloss_common_capitalized_words_are_not_names() {
    let quote = "We remember less than we think, and forget more than we know.";
    let ctx = gloss::build(quote, None).ctx;
    let rejected: Vec<&str> = [
        "Suggests that the Internet lets us forget more than we know.",
        "Suggests that memory, in English as in life, is selective.",
        "Suggests that every Monday we forget the lessons of the week.",
    ]
    .into_iter()
    .filter(|text| {
        let mut out = gloss::Out {
            gloss: (*text).into(),
        };
        fatal_count(&out.validate(&ctx)) > 0
    })
    .collect();
    assert!(
        rejected.is_empty(),
        "glosses rejected for naming nobody: {rejected:#?}"
    );
}

/// The harvest schema declares `turns` items as a bare `integer`, so a schema-valid answer may contain a negative or
/// out-of-range number, but `InsightOut::turns` is `Vec<u32>`: the whole harvest answer then fails to parse (local
/// repair cannot fix it, and harvest has no fallback).
#[test]
#[ignore = "review finding: harvest schema allows integers that InsightOut cannot hold"]
fn harvest_schema_valid_turn_numbers_always_deserialize() {
    let schema = harvest::Out::schema(&harvest::build(&[(1, TurnRole::User, "hi")], "").ctx);
    let turn_items = &schema["properties"]["insights"]["items"]["properties"]["turns"]["items"];
    assert_eq!(turn_items["type"], "integer");
    assert!(
        turn_items.get("enum").is_some() || turn_items.get("minimum").is_some(),
        "turn items are unconstrained integers: {turn_items}"
    );
    for turns in ["[-1]", "[4294967296]"] {
        let raw = format!(
            r#"{{"insights":[{{"statement":"A claim.","kind":"claim","turns":{turns},"user_words":""}}],
            "thesis_suggestion":"","open_questions":[],"strongest_unanswered_objection":""}}"#
        );
        let parsed = serde_json::from_str::<harvest::Out>(&raw);
        assert!(
            parsed.is_ok(),
            "schema-valid turns {turns} cannot be parsed: {parsed:?}"
        );
    }
}

/// §8.2 rule 3: properties are generated in the order they appear in the `format` JSON. The schema `Value` is
/// serialized with sorted keys (serde_json without `preserve_order`), so the critic writes its comment before the
/// quote that locates it, and analyze decides `kind` and `title` after the queries.
#[test]
#[ignore = "review finding: schema property order on the wire is alphabetical, not generation order"]
fn schemas_reach_the_wire_in_generation_order() {
    let ctx = ValidationCtx::default();
    let critic = serde_json::to_string(&critic::Out::schema(&ctx)).expect("serialize");
    let quote = critic.find(r#""quote":{"#).expect("quote property");
    let comment = critic.find(r#""comment":{"#).expect("comment property");
    assert!(
        quote < comment,
        "critic comment items: the quote must be generated before the comment: {critic}"
    );
    let analyze = serde_json::to_string(&analyze::Out::schema(&ctx)).expect("serialize");
    let language = analyze.find(r#""language":{"#).expect("language");
    let kind = analyze.find(r#""kind":{"#).expect("kind");
    let queries = analyze
        .find(r#""keyword_queries":{"#)
        .expect("keyword_queries");
    assert!(
        language < kind && kind < queries,
        "analyze: kind must come before the queries: {analyze}"
    );
}

/// §8.4: "Queries are stripped of quotes and operators"; "Tags are ... stripped of `#`".
#[test]
#[ignore = "review finding: operators hidden behind brackets or quotes survive query cleaning; inner # survives"]
fn queries_lose_every_operator_and_tags_every_hash() {
    let original = "Seneca on anger and fear in modern life";
    let mut out = analyze::Out {
        language: "en".into(),
        kind: "thought".into(),
        quote: QuoteOut::default(),
        title: "Anger and fear".into(),
        entities: vec![EntityOut {
            name: "Seneca".into(),
            kind: "person".into(),
        }],
        tags: vec!["#stoicism #ethics".into()],
        domains: vec!["philosophy".into()],
        keyword_queries: vec![
            "Seneca (-modern) anger".into(),
            "Seneca \"AND\" fear".into(),
            "\"site:plato.stanford.edu\" anger".into(),
        ],
        semantic_query: "Seneca on anger.".into(),
    };
    let ctx = ValidationCtx {
        original: Some(original.into()),
        ..ValidationCtx::default()
    };
    out.validate(&ctx);
    let survivors: Vec<String> = out
        .keyword_queries
        .iter()
        .flat_map(|q| q.split_whitespace())
        .filter(|t| t.starts_with('-') || *t == "AND" || t.contains("site:"))
        .map(str::to_owned)
        .chain(out.tags.iter().filter(|t| t.contains('#')).cloned())
        .collect();
    assert!(
        survivors.is_empty(),
        "operators/hashes survived: {survivors:?} in queries {:?} and tags {:?}",
        out.keyword_queries,
        out.tags
    );
}

/// A candidate with `user_words` is saved with the author's words as its original ("your words", §8.9). A two-word
/// fragment, unrelated to the statement it supposedly expresses, is accepted as such.
#[test]
#[ignore = "review finding: trivial or unrelated user_words become the saved original"]
fn harvest_user_words_must_express_the_statement() {
    let p = harvest::build(
        &[
            (
                1,
                TurnRole::User,
                "A habit is a vote for the person I want to become.",
            ),
            (2, TurnRole::Assistant, "Is every vote counted equally?"),
        ],
        "",
    );
    let mut out = harvest::Out {
        insights: vec![InsightOut {
            statement: "Some habits are compulsions rather than choices.".into(),
            kind: "objection".into(),
            turns: vec![2],
            user_words: "a habit".into(),
        }],
        ..harvest::Out::default()
    };
    out.validate(&p.ctx);
    let words = &out.insights[0].user_words;
    assert!(
        words.is_empty(),
        "a two-word fragment unrelated to the statement was kept as the author's words: {words:?}"
    );
}

/// §8.9 Interlocutor: "Argue ... from {thinker}'s published views". The static spec cannot carry the thinker and the
/// mode opens with the model (no author message yet), so the guide sends a literal placeholder.
#[test]
#[ignore = "review finding: Interlocutor sends a literal [thinker] placeholder in a model-opened mode"]
fn interlocutor_guide_names_no_placeholder() {
    let spec = dialogue::spec(DialogueMode::Interlocutor);
    let guide = dialogue::render_guide(&GuideParts {
        mode_switch: None,
        phase: &spec.phases[0],
        move_spec: None,
        challenge: Challenge::Firm,
        steer: None,
        max_words: spec.max_words,
        lints: &[],
        turn: 1,
        record_note: None,
        book_change: None,
    });
    assert!(
        !guide.contains("[thinker]") && !spec.system.contains("[thinker]"),
        "placeholder sent to the model: {guide}"
    );
}

/// §8.4: `quote.text` is "replaced by the exact original substring" it aligns to. A quotation that itself contains
/// quoted speech of three words or more is cut down to the inner quoted phrase, because `quote_core` runs on the
/// aligned slice (where the outer marks and attribution are gone) and picks the longest inner quoted span.
#[test]
fn quotation_containing_quoted_speech_is_kept_whole() {
    let mut wrong = Vec::new();
    for full in [
        // Quoted speech of 3+ words inside the quotation.
        "Never trust anyone who says \"I am being honest with you\" to your face.",
        // A spaced hyphen followed by a capitalized clause inside the quotation reads as an attribution tail.
        "Be yourself - Everyone else is already taken.",
    ] {
        let original = format!("\u{201C}{full}\u{201D} \u{2014} Oscar Wilde");
        let mut out = analyze::Out {
            language: "en".into(),
            kind: "quote".into(),
            quote: QuoteOut {
                text: full.into(),
                author: "Oscar Wilde".into(),
                work: String::new(),
                locator: String::new(),
            },
            ..analyze::Out::default()
        };
        let ctx = ValidationCtx {
            original: Some(original.clone()),
            ..ValidationCtx::default()
        };
        out.validate(&ctx);
        if out.quote.text != full {
            wrong.push((original, out.quote.text));
        }
    }
    assert!(wrong.is_empty(), "quotations cut short: {wrong:#?}");
}

/// §8.2 rule 9 / "a name inside the quotation is no attribution": when the attribution-tail heuristic cuts a
/// quotation short, the cut-off words count as "outside" the quotation, so a name the quotation merely mentions
/// becomes an `InText` attribution.
#[test]
fn a_name_mentioned_inside_an_unattributed_quotation_is_no_attribution() {
    // The model copies the quoted words without the marks, as the few-shot answer does.
    let words = "We suffer more in imagination than in reality - Seneca knew this well.";
    let original = format!("\u{201C}{words}\u{201D}");
    let mut out = analyze::Out {
        language: "en".into(),
        kind: "quote".into(),
        quote: QuoteOut {
            text: words.into(),
            author: "Seneca".into(),
            work: String::new(),
            locator: String::new(),
        },
        ..analyze::Out::default()
    };
    let ctx = ValidationCtx {
        original: Some(original),
        ..ValidationCtx::default()
    };
    out.validate(&ctx);
    assert_eq!(
        out.quote.author, "",
        "quote text {:?} attributed to a name inside the quotation",
        out.quote.text
    );
}

/// Robustness (passes): odd quote shapes never panic the analyze validator and keep the exact-substring guarantee.
#[test]
fn analyze_quote_edge_cases_keep_exact_substrings() {
    let cases = [
        "\u{201C}\u{201D}",
        "\u{2014} Seneca",
        ">",
        "> \u{201C}",
        "\"a\" \"b c d\" \u{2014} X",
        "\u{201E}Wir leiden \u{f6}fter in der Vorstellung\u{201C} \u{2014} Seneca",
        "\u{ab} Nous souffrons plus souvent \u{bb} \u{2014}",
        "line one\n\u{2014}",
        "x \u{2014} \u{2014} \u{2014}",
        "\u{3b1}\u{3b2}\u{3b3} \u{2013} \u{0394}\u{3b9}\u{3bf}\u{3b3}\u{3ad}\u{3bd}\u{3b7}\u{3c2}",
    ];
    for original in cases {
        for proposed in ["", original, "Seneca", "\u{201C}", "b c d"] {
            let mut out = analyze::Out {
                language: "en".into(),
                kind: "quote".into(),
                quote: QuoteOut {
                    text: proposed.into(),
                    author: "Seneca".into(),
                    work: "Letters".into(),
                    locator: "13".into(),
                },
                ..analyze::Out::default()
            };
            let ctx = ValidationCtx {
                original: Some(original.into()),
                ..ValidationCtx::default()
            };
            let issues = out.validate(&ctx);
            assert_eq!(fatal_count(&issues), 0);
            assert!(
                out.quote.text.is_empty() || original.contains(&out.quote.text),
                "{original:?} / {proposed:?} -> {:?}",
                out.quote.text
            );
            let fb = analyze::Out::fallback(&ctx).expect("fallback");
            assert!(fb.quote.text.is_empty() || original.contains(&fb.quote.text));
        }
    }
}
