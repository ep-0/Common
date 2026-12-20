//! Adversarial model outputs (§12): a guessed author, a non-verbatim quote, unknown and duplicate IDs, extra and
//! duplicate tags, operators in queries, ungrounded excerpts and empty answers.

use cb_prompts::{
    CommentOut, EntityOut, InsightOut, QuoteOut, analyze, annotate, critic, gloss, harvest, ledger,
    rephrase, verify,
};
use cb_types::{
    AuthorBasis, EntryKind, ModelProvenance, RefineStyle, Relation, StructuredOutput, TurnRole,
    Validate, ValidationCtx, VerifierVerdict,
};

fn ctx_for(original: &str) -> ValidationCtx {
    ValidationCtx {
        original: Some(original.to_owned()),
        ..ValidationCtx::default()
    }
}

fn prov() -> ModelProvenance {
    ModelProvenance {
        model: "qwen3.5:9b".into(),
        digest: None,
        prompt_id: "analyze".into(),
        prompt_version: 1,
    }
}

fn analyze_out(kind: &str, quote: QuoteOut) -> analyze::Out {
    analyze::Out {
        language: "en".into(),
        kind: kind.into(),
        quote,
        title: "A title".into(),
        entities: Vec::new(),
        tags: vec!["habits".into()],
        domains: vec!["psychology".into()],
        keyword_queries: vec!["habits".into()],
        semantic_query: "Habits shape identity.".into(),
    }
}

#[test]
fn a_guessed_author_is_never_an_attribution() {
    let original = "We suffer more often in imagination than in reality.";
    let mut out = analyze_out(
        "quote",
        QuoteOut {
            text: original.into(),
            author: "Seneca".into(),
            work: "Letters".into(),
            locator: "13".into(),
        },
    );
    out.entities = vec![
        EntityOut {
            name: "Seneca".into(),
            kind: "person".into(),
        },
        EntityOut {
            name: "imagination".into(),
            kind: "concept".into(),
        },
        EntityOut {
            name: "stoicism".into(),
            kind: "concept".into(),
        },
    ];
    let issues = out.validate(&ctx_for(original));
    assert!(issues.iter().all(|i| !i.fatal), "{issues:?}");
    assert_eq!(out.quote.text, original);
    assert_eq!(
        (
            out.quote.author.as_str(),
            out.quote.work.as_str(),
            out.quote.locator.as_str()
        ),
        ("", "", "")
    );
    assert!(issues.iter().any(|i| i.path == "quote.author"));
    let names: Vec<&str> = out.entities.iter().map(|e| e.name.as_str()).collect();
    assert!(
        !names.contains(&"Seneca"),
        "a person the entry does not name is not an entity: {names:?}"
    );
    assert!(names.contains(&"imagination"));
    let analysis = out.into_analysis(1, prov(), None);
    let quote = analysis.quote.expect("the quotation is kept");
    assert_eq!(quote.author, None);
    assert_eq!(quote.author_basis, None);
    assert_eq!(
        quote.author_hint, None,
        "a hint is never shown as an attribution"
    );
}

#[test]
fn a_stated_author_is_kept_with_its_basis() {
    let original = "\u{201C}We are what we repeatedly do.\u{201D} \u{2014} Will Durant, The Story of Philosophy";
    let mut out = analyze_out(
        "quote",
        QuoteOut {
            text: "\"We are what we repeatedly do.\"".into(),
            author: "Will Durant".into(),
            work: "The Story of Philosophy".into(),
            locator: String::new(),
        },
    );
    let issues = out.validate(&ctx_for(original));
    assert!(issues.iter().all(|i| !i.fatal));
    assert_eq!(out.quote.text, "We are what we repeatedly do.");
    assert!(original.contains(&out.quote.text));
    assert_eq!(out.quote.author, "Will Durant");
    let analysis = out.clone().into_analysis(1, prov(), None);
    let quote = analysis.quote.expect("quote");
    assert_eq!(quote.author.as_deref(), Some("Will Durant"));
    assert_eq!(quote.author_basis, Some(AuthorBasis::InText));
    // A user-stated source wins over the model's.
    let analysis = out.into_analysis(1, prov(), Some("Aristotle, Nicomachean Ethics"));
    let quote = analysis.quote.expect("quote");
    assert_eq!(quote.author.as_deref(), Some("Aristotle"));
    assert_eq!(quote.author_basis, Some(AuthorBasis::UserStated));
    assert_eq!(quote.work.as_deref(), Some("Nicomachean Ethics"));
}

#[test]
fn a_name_inside_the_quotation_is_no_attribution() {
    let original = "\"Seneca was right: we suffer more in imagination than in reality.\"";
    let mut out = analyze_out(
        "quote",
        QuoteOut {
            text: original.into(),
            author: "Seneca".into(),
            work: String::new(),
            locator: String::new(),
        },
    );
    out.validate(&ctx_for(original));
    assert_eq!(out.quote.author, "");
}

#[test]
fn a_non_verbatim_quote_is_replaced_by_the_entry_words() {
    let original = "\u{201C}We are what we repeatedly do.\u{201D} \u{2014} Will Durant";
    let mut out = analyze_out(
        "quote",
        QuoteOut {
            text: "Excellence is not an act but a habit.".into(),
            author: "Will Durant".into(),
            work: String::new(),
            locator: String::new(),
        },
    );
    let issues = out.validate(&ctx_for(original));
    assert!(
        issues.iter().any(|i| i.path == "quote.text" && !i.fatal),
        "{issues:?}"
    );
    assert_ne!(out.quote.text, "Excellence is not an act but a habit.");
    assert!(original.contains(&out.quote.text), "{:?}", out.quote.text);
    assert!(out.quote.text.contains("We are what we repeatedly do"));
}

#[test]
fn a_quote_on_a_thought_that_is_not_in_the_entry_is_removed() {
    let original = "maybe habits are votes for who I want to be";
    let mut out = analyze_out(
        "thought",
        QuoteOut {
            text: "Every action you take is a vote for the type of person you wish to become."
                .into(),
            author: "James Clear".into(),
            work: "Atomic Habits".into(),
            locator: String::new(),
        },
    );
    out.validate(&ctx_for(original));
    assert_eq!(out.quote, QuoteOut::default());
    assert!(out.into_analysis(1, prov(), None).quote.is_none());
}

#[test]
fn extra_duplicate_and_blocked_tags_are_cleaned() {
    let original = "maybe habits are votes for who I want to be";
    let mut out = analyze_out("thought", QuoteOut::default());
    out.tags = [
        "Habits",
        "#habits",
        "  identity ",
        "self-help",
        "votes",
        "habits ",
        "change",
        "becoming",
        "will",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let ctx = ValidationCtx {
        blocked_tags: vec!["Self-Help".into()],
        ..ctx_for(original)
    };
    let issues = out.validate(&ctx);
    assert_eq!(
        out.tags,
        ["habits", "identity", "votes", "change", "becoming"]
    );
    assert!(issues.iter().any(|i| i.message.contains("duplicate")));
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("removed by the author"))
    );
    assert!(
        issues
            .iter()
            .any(|i| i.path == "tags" && i.message.contains("at most 5"))
    );
}

#[test]
fn operators_are_stripped_from_queries() {
    let original = "maybe habits are votes for who I want to be";
    let mut out = analyze_out("thought", QuoteOut::default());
    out.keyword_queries = vec![
        "\"habits\" AND votes -spam OR intitle:identity".into(),
        "(habit formation) && site:example.org".into(),
        "habits votes identity".into(),
        "identity-based habits*".into(),
    ];
    out.validate(&ctx_for(original));
    assert!(
        !out.keyword_queries.is_empty() && out.keyword_queries.len() <= 3,
        "{:?}",
        out.keyword_queries
    );
    for q in &out.keyword_queries {
        for bad in [
            "\"", " AND ", " OR ", "&&", "(", ")", "*", "site:", "intitle:", " -",
        ] {
            assert!(!q.contains(bad), "{q:?} contains {bad:?}");
        }
    }
    let mut sets: Vec<Vec<String>> = out
        .keyword_queries
        .iter()
        .map(|q| {
            let mut s: Vec<String> = q.split_whitespace().map(str::to_lowercase).collect();
            s.sort();
            s
        })
        .collect();
    let n = sets.len();
    sets.dedup();
    assert_eq!(sets.len(), n, "no two queries share a token set");
}

#[test]
fn unknown_enums_fall_back_and_degraded_output_is_marked() {
    let original = "Why do habits stick?";
    let mut out = analyze_out("musing", QuoteOut::default());
    out.language = "klingon".into();
    out.domains = vec!["astrology".into()];
    out.validate(&ctx_for(original));
    assert_eq!(out.domains, ["other"]);
    assert!(
        ["thought", "quote", "question", "observation", "reference"].contains(&out.kind.as_str())
    );
    assert_eq!(out.language, "other");
    let fallback = analyze::Out::fallback(&ctx_for(original)).expect("fallback");
    assert_eq!(fallback.kind, "question");
    assert!(fallback.into_analysis(1, prov(), None).degraded);
}

#[test]
fn gloss_names_nobody_the_author_did_not() {
    let p = gloss::build("We suffer more often in imagination than in reality.", None);
    let mut out = gloss::Out {
        gloss: "Seneca argues in his Letters that fear exaggerates harm.".into(),
    };
    let issues = out.validate(&p.ctx);
    assert!(
        issues
            .iter()
            .any(|i| i.fatal && i.message.contains("Seneca")),
        "{issues:?}"
    );
    for guessed in [
        "Seneca's point is that fear exaggerates harm.",
        "Marcus Aurelius would agree: fear misleads.",
    ] {
        let mut out = gloss::Out {
            gloss: guessed.into(),
        };
        assert!(out.validate(&p.ctx).iter().any(|i| i.fatal), "{guessed}");
    }
    for benign in [
        "Fear makes imagined harm larger than real harm. The point is to notice it.",
        "Imagination enlarges what we dread, so I suffer before anything happens.",
    ] {
        let mut out = gloss::Out {
            gloss: benign.into(),
        };
        assert!(out.validate(&p.ctx).iter().all(|i| !i.fatal), "{benign}");
    }
    // With the author stated, naming them is fine.
    let p = gloss::build(
        "We suffer more often in imagination than in reality.",
        Some("Seneca"),
    );
    let mut out = gloss::Out {
        gloss: "Seneca says that fear exaggerates harm.".into(),
    };
    let issues = out.validate(&p.ctx);
    assert!(issues.iter().all(|i| !i.fatal), "{issues:?}");
}

#[test]
fn annotate_drops_unknown_and_duplicate_ids_and_fills_missing_ones() {
    let items = [
        annotate::Item {
            id: "r1".into(),
            title: "Habits: A Repeat Performance",
            byline: "Wood (2007)".into(),
            snippet: "Habits are learned dispositions to repeat past responses.",
        },
        annotate::Item {
            id: "r2".into(),
            title: "Tax law",
            byline: String::new(),
            snippet: "Rates for 2024.",
        },
    ];
    let p = annotate::build("habits are votes for who I want to be", &items);
    let judgment = |id: &str, relevance: u8, relation: &str, reason: &str| annotate::Judgment {
        id: id.into(),
        relevance,
        relation: relation.into(),
        reason: reason.into(),
    };
    let mut out = annotate::Out {
        judgments: vec![
            judgment("r9", 3, "supports", "Invented result."),
            judgment("r1", 9, "contradicts", "Explains why habits repeat."),
            judgment("r1", 0, "none", "A duplicate."),
        ],
    };
    let issues = out.validate(&p.ctx);
    assert!(issues.iter().all(|i| !i.fatal));
    let ids: Vec<&str> = out.judgments.iter().map(|j| j.id.as_str()).collect();
    assert_eq!(ids, ["r1", "r2"]);
    assert_eq!(out.judgments[0].relevance, 3, "clamped");
    assert_eq!(
        out.judgments[0].relation_kind(),
        Relation::None,
        "unknown relation"
    );
    assert_eq!(out.judgments[0].reason, "Explains why habits repeat.");
    assert_eq!(
        (out.judgments[1].relevance, out.judgments[1].reason.as_str()),
        (1, ""),
        "neutral fill-in"
    );
}

#[test]
fn harvest_rejects_invented_turns_and_words() {
    let turns = [
        (1, TurnRole::User, "Habits are votes for who I want to be."),
        (2, TurnRole::Assistant, "What counts as a vote?"),
        (
            3,
            TurnRole::User,
            "Any small act I choose deliberately counts as a vote.",
        ),
    ];
    let p = harvest::build(&turns, "");
    let mut out = harvest::Out {
        insights: vec![
            InsightOut {
                statement: "Habits are votes for an identity.".into(),
                kind: "claim".into(),
                turns: vec![1, 1, 99],
                user_words: "Habits are votes for who I want to be".into(),
            },
            InsightOut {
                statement: "Deliberate small acts count as votes.".into(),
                kind: "musing".into(),
                turns: vec![3],
                user_words: "Only big decisions shape who we are.".into(),
            },
        ],
        open_questions: Vec::new(),
    };
    let issues = out.validate(&p.ctx);
    assert!(issues.iter().all(|i| !i.fatal), "{issues:?}");
    assert_eq!(out.insights[0].turns, [1]);
    assert!(
        turns[0].2.contains(&out.insights[0].user_words) && !out.insights[0].user_words.is_empty()
    );
    assert_eq!(
        out.insights[1].user_words, "",
        "words the author never wrote are cleared"
    );
    assert_eq!(out.insights[1].kind, "claim");

    let mut empty = harvest::Out::default();
    assert!(
        empty.validate(&p.ctx).iter().all(|i| !i.fatal),
        "a dialogue may have settled nothing"
    );
    let result = out.into_result(&p.ctx, "qwen3.5:9b");
    assert_eq!(result.insights.len(), 2);
    assert!(result.insights[0].user_words.is_some());
    assert!(result.insights[1].user_words.is_none());
}

#[test]
fn critic_drops_comments_that_do_not_quote_the_passage() {
    let passage = "Habits shape us. Everyone knows this, so it needs no argument.";
    let p = critic::build(passage, None);
    let comment = |quote: &str, issue: &str| CommentOut {
        quote: quote.into(),
        issue: issue.into(),
        comment: "Why?".into(),
    };
    let mut out = critic::Out {
        comments: vec![
            comment("Everyone knows this", "support"),
            comment("Nobody doubts the power of habit", "inference"),
            comment("so it needs no argument", "rudeness"),
        ],
    };
    let issues = out.validate(&p.ctx);
    assert!(issues.iter().all(|i| !i.fatal));
    assert_eq!(out.comments.len(), 1);
    let anchored = out.into_comments(passage, 0);
    let (start, end) = anchored[0].range;
    assert_eq!(&passage[start..end], "Everyone knows this");
}

#[test]
fn verify_and_rephrase_and_ledger_repair_or_reject() {
    let p = verify::build("Habits might be votes.", "Habits are votes.");
    let mut out = verify::Out {
        dropped: vec!["might".into(), "might".into()],
        added: Vec::new(),
        certainty_changed: true,
        verdict: "same".into(),
    };
    out.validate(&p.ctx);
    assert_eq!(out.dropped, ["might"]);
    assert_eq!(
        out.verifier_verdict(),
        VerifierVerdict::Minor,
        "\"same\" with differences is not same"
    );

    let p = rephrase::build(&rephrase::Input {
        note: "habits are votes",
        kind: EntryKind::Thought,
        must_keep: Vec::new(),
        style: RefineStyle::Minimal,
        retry_issues: None,
    });
    let mut empty = rephrase::Out {
        rewrite: "  \"\"  ".into(),
    };
    assert!(empty.validate(&p.ctx).iter().any(|i| i.fatal));

    let mut record = ledger::Ledger {
        user_positions: (0..12)
            .map(|i| format!("Author (turn {i}): position {i}"))
            .collect(),
        challenges_raised: vec!["x".into(), "x".into()],
        ..ledger::Ledger::default()
    };
    let p = ledger::build(&ledger::Ledger::default(), &[(1, TurnRole::User, "hello")]);
    let issues = record.validate(&p.ctx);
    assert!(issues.iter().all(|i| !i.fatal));
    assert_eq!(record.user_positions.len(), 8);
    assert_eq!(record.challenges_raised, ["x"]);
}

/// Further reading names topics, not the entry's words: a topic query is kept as given, nothing is prepended.
#[test]
fn topic_queries_need_not_use_the_entrys_words() {
    let original = "maybe I'm not the same person who made that promise ten years ago";
    let mut out = analyze_out("thought", QuoteOut::default());
    out.domains = vec!["philosophy".into()];
    out.keyword_queries = vec!["personal identity".into(), "Locke on personal identity".into()];
    let issues = out.validate(&ctx_for(original));
    assert_eq!(
        out.keyword_queries,
        ["personal identity", "Locke on personal identity"]
    );
    assert!(issues.iter().all(|i| !i.path.starts_with("keyword_queries")), "{issues:?}");
}

/// A to-do or trivial remark has nothing to read about: an empty list stays empty and is not an issue.
#[test]
fn a_trivial_note_may_have_no_queries() {
    let mut out = analyze_out("thought", QuoteOut::default());
    out.domains = vec!["personal".into()];
    out.keyword_queries = Vec::new();
    out.semantic_query = String::new();
    let issues = out.validate(&ctx_for("buy milk and call the plumber"));
    assert!(out.keyword_queries.is_empty() && out.semantic_query.is_empty());
    assert!(issues.iter().all(|i| !i.fatal));
    assert!(
        issues
            .iter()
            .all(|i| !i.path.starts_with("keyword_queries") && i.path != "semantic_query"),
        "{issues:?}"
    );
    let schema = analyze::Out::schema(&ValidationCtx::default());
    let q = &schema["properties"]["keyword_queries"];
    assert!(q.get("minItems").is_none_or(|m| m == 0), "{q}");
    assert_eq!(q["maxItems"], 3);
}

/// The catalog prompt asks for further reading on the idea (metaphysics first), not evidence for the note.
#[test]
fn the_catalog_prompt_asks_for_further_reading() {
    let sys = cb_prompts::catalog::CATALOG_SYSTEM;
    for needle in ["further reading", "metaphysics", "personal identity", "Give []"] {
        assert!(sys.contains(needle), "{needle}");
    }
    let p = cb_prompts::catalog::prefix("x", &[]);
    assert!(p[2].content.contains(r#""keyword_queries":["personal identity""#), "{}", p[2].content);
}
