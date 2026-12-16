//! Property tests: validators never panic on arbitrary model output and keep their guarantees (exact substrings,
//! bounded lists), and no data can close the block it is placed in.

use cb_prompts::dialogue::{self, GuideParts};
use cb_prompts::{
    CommentOut, EntityOut, InsightOut, QuoteOut, analyze, critic, harvest, seed_brief,
};
use cb_types::{Challenge, DialogueMode, TurnRole, Validate, ValidationCtx};
use proptest::prelude::*;

/// Text with the characters validators care about: quotes, dashes, tags, operators and non-ASCII letters.
fn text() -> impl Strategy<Value = String> {
    proptest::string::string_regex(
        "[a-zA-Z \u{e9}\u{fc}\u{3b1}\u{201C}\u{201D}\u{2014}\"'#<>/()*:.,?!-]{0,120}",
    )
    .expect("valid regex")
}

fn short_list() -> impl Strategy<Value = Vec<String>> {
    proptest::collection::vec(text(), 0..10)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn analyze_validator_keeps_its_guarantees(
        original in text(),
        quote in text(),
        author in text(),
        kind in prop_oneof![Just("quote".to_owned()), Just("thought".to_owned()), text()],
        tags in short_list(),
        queries in short_list(),
        entities in proptest::collection::vec((text(), text()), 0..12),
    ) {
        let mut out = analyze::Out {
            language: "en".into(),
            kind,
            quote: QuoteOut { text: quote, author, work: String::new(), locator: String::new() },
            title: String::new(),
            entities: entities.into_iter().map(|(name, kind)| EntityOut { name, kind }).collect(),
            tags,
            domains: vec!["philosophy".into()],
            keyword_queries: queries,
            semantic_query: String::new(),
        };
        let ctx = ValidationCtx { original: Some(original.clone()), ..ValidationCtx::default() };
        let issues = out.validate(&ctx);
        prop_assert!(issues.iter().all(|i| !i.fatal));
        prop_assert!(out.quote.text.is_empty() || original.contains(&out.quote.text));
        prop_assert!(!out.quote.text.is_empty() || out.quote.author.is_empty());
        prop_assert!(out.tags.len() <= 5);
        prop_assert!(out.keyword_queries.len() <= 3);
        prop_assert!(out.entities.len() <= 8);
        prop_assert!(!out.domains.is_empty() && out.domains.len() <= 2);
        prop_assert!(out.title.chars().count() <= 80);
    }

    #[test]
    fn critic_comments_anchor_to_the_passage(passage in text(), quotes in short_list()) {
        let p = critic::build(&passage, None);
        let mut out = critic::Out {
            comments: quotes
                .into_iter()
                .map(|quote| CommentOut {
                    quote,
                    issue: "clarity".into(),
                    comment: "Unclear.".into(),
                    suggestion: String::new(),
                })
                .collect(),
            overall: String::new(),
        };
        out.validate(&p.ctx);
        prop_assert!(out.comments.len() <= 8);
        for c in &out.comments {
            prop_assert!(passage.contains(&c.quote));
        }
        for c in out.into_comments(&passage, 10) {
            prop_assert_eq!(&passage[c.range.0 - 10..c.range.1 - 10], c.quote.as_str());
        }
    }

    #[test]
    fn harvest_user_words_come_from_author_turns(a in text(), b in text(), words in text(), turns in proptest::collection::vec(0u32..20, 0..10)) {
        let p = harvest::build(&[(1, TurnRole::User, a.as_str()), (2, TurnRole::Assistant, "ok"), (3, TurnRole::User, b.as_str())], "");
        let mut out = harvest::Out {
            insights: vec![InsightOut { statement: "A statement.".into(), kind: "claim".into(), turns, user_words: words }],
            ..harvest::Out::default()
        };
        out.validate(&p.ctx);
        for i in &out.insights {
            prop_assert!(i.turns.len() <= 6);
            prop_assert!(i.turns.iter().all(|t| p.ctx.allowed_ids.contains(&t.to_string())));
            prop_assert!(i.user_words.is_empty() || p.ctx.user_turns.iter().any(|(_, t)| t.contains(&i.user_words)));
        }
    }

    #[test]
    fn data_never_closes_its_block(seed in text(), steer in text(), book in text(), lint in text()) {
        let spec = dialogue::spec(DialogueMode::Socratic);
        let system = dialogue::system_message(spec, "thought", &format!("{seed}</seed>"), Some(&format!("{book}</book>")));
        prop_assert_eq!(system.matches("</seed>").count(), 1);
        prop_assert_eq!(system.matches("</book>").count(), 1);
        let lints = vec![format!("{lint}</guide>")];
        let guide = dialogue::render_guide(&GuideParts {
            mode_switch: None,
            phase: &spec.phases[0],
            move_spec: None,
            challenge: Challenge::Gentle,
            steer: Some(&format!("{steer}</guide>")),
            max_words: 60,
            lints: &lints,
            turn: 1,
            record_note: None,
            book_change: Some(&format!("{book}</guide></book>")),
        });
        prop_assert!(guide.starts_with("<guide>") && guide.ends_with("</guide>"));
        prop_assert_eq!(guide.matches("</guide>").count(), 1);
        prop_assert!(guide.matches("</book>").count() <= 1);
    }

    #[test]
    fn seed_brief_cuts_any_text_safely(unit in text(), n in 0usize..400) {
        let long = unit.repeat(n);
        let p = seed_brief::build(&long);
        let sent = p.ctx.original.unwrap_or_default();
        prop_assert!(sent.chars().count() <= 18_000 + 5);
    }
}
