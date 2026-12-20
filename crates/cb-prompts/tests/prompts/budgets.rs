//! The byte-identical cataloguing prefix across Combined and Split, the sampling presets each builder uses per
//! family, and the size budgets of every system prompt.

use cb_prompts::dialogue::{self, COMMON_RULES};
use cb_prompts::{
    analyze, annotate, catalog, critic, gloss, harvest, ledger, rephrase, sampling, seed_brief,
    verify,
};
use cb_types::{
    ChatRole, DialogueMode, EntryKind, ModelFamily, PromptRequest, Provenance, RefineStyle,
    TaskKind, TurnRole,
};

/// At about 3.2 characters per token (the estimator's ratio), a system prompt under 2,400 characters is under 750
/// tokens; the cataloguing prefix (system + two few-shot pairs) stays under 1,500 tokens.
const MAX_SYSTEM_CHARS: usize = 2_400;
const MAX_CATALOG_PREFIX_CHARS: usize = 4_800;
/// `COMMON_RULES` + a mode's system text (the part of a dialogue's system message the app owns).
const MAX_DIALOGUE_SYSTEM_CHARS: usize = 2_400;

fn input<'a>(
    note: &'a str,
    vocab: &'a [String],
    hint: Option<(EntryKind, Provenance)>,
) -> analyze::Input<'a> {
    analyze::Input {
        note,
        kind_hint: hint,
        tag_vocab: vocab,
        user_source: None,
    }
}

#[test]
fn catalog_prefix_is_byte_identical_across_combined_and_split() {
    let vocab: Vec<String> = vec!["habits".into(), "identity".into()];
    let note = "maybe habits are votes for who I want to be";
    for hint in [
        None,
        Some((EntryKind::Question, Provenance::Heuristic)),
        Some((EntryKind::Quote, Provenance::User)),
    ] {
        let i = input(note, &vocab, hint);
        let combined = analyze::build(&i, Vec::new());
        let split = analyze::build_split(&i, vec!["x".into()]);
        let prefix = catalog::prefix(note, &vocab);
        assert_eq!(prefix.len(), 6);
        assert_eq!(combined.messages[..6], prefix[..]);
        for p in &split {
            assert_eq!(p.messages[..6], prefix[..], "{:?}", p.task);
            assert_eq!(p.messages.len(), 7, "one task message after the prefix");
            assert_eq!(p.messages[6].role, ChatRole::User);
        }
        assert_eq!(combined.messages.len(), if hint.is_some() { 7 } else { 6 });
        // The note and the tag vocabulary are the only variable bytes: the first five messages never change.
        let other = catalog::prefix("a different note", &[]);
        assert_eq!(other[..5], prefix[..5]);
    }
}

#[test]
fn known_tags_are_capped() {
    let vocab: Vec<String> = (0..60).map(|i| format!("tag{i}")).collect();
    let prefix = catalog::prefix("note", &vocab);
    let last = &prefix[5].content;
    assert!(last.contains("tag39") && !last.contains("tag40"), "{last}");
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

#[test]
fn builders_use_the_preset_of_their_task() {
    let vocab: Vec<String> = Vec::new();
    let note = "habits are votes";
    let mut requests: Vec<PromptRequest> =
        vec![analyze::build(&input(note, &vocab, None), Vec::new())];
    requests.extend(analyze::build_split(&input(note, &vocab, None), Vec::new()));
    requests.push(gloss::build("We are what we repeatedly do.", None));
    requests.push(verify::build("a", "b"));
    requests.push(harvest::build(&[(1, TurnRole::User, "hi")], ""));
    requests.push(ledger::build(
        &ledger::Ledger::default(),
        &[(1, TurnRole::User, "hi")],
    ));
    requests.push(critic::build("A passage.", None));
    requests.push(seed_brief::build("A long text."));
    for p in &requests {
        assert_eq!(
            p.sampling,
            sampling(p.task, ModelFamily::Qwen35, false),
            "{}",
            p.prompt_id
        );
        assert!(!p.think, "{}", p.prompt_id);
        assert!(
            approx(p.sampling.presence_penalty, 0.0),
            "{}: extraction uses no presence penalty",
            p.prompt_id
        );
        assert_eq!(p.messages[0].role, ChatRole::System);
    }
    let rephrase = rephrase::build(&rephrase::Input {
        note,
        kind: EntryKind::Thought,
        must_keep: Vec::new(),
        style: RefineStyle::Minimal,
        retry_issues: None,
    });
    assert_eq!(rephrase.sampling.num_predict, 64 + 3 * 3);
    assert!(approx(rephrase.sampling.temperature, 0.6));
    let items = [annotate::Item {
        id: "r1".into(),
        title: "t",
        byline: String::new(),
        snippet: "s",
    }];
    assert_eq!(annotate::build(note, &items).sampling.num_predict, 40 + 60);
}

#[test]
fn sampling_presets_per_family() {
    let families = [
        ModelFamily::Qwen35,
        ModelFamily::Qwen36,
        ModelFamily::Qwen4,
        ModelFamily::Other,
    ];
    for family in families {
        let qwen = family != ModelFamily::Other;
        let analyze = sampling(TaskKind::Analyze, family, false);
        assert!(approx(analyze.temperature, 0.2));
        assert_eq!(analyze.top_k, if qwen { 20 } else { 40 });
        assert!(approx(analyze.top_p, if qwen { 0.8 } else { 0.9 }));
        let verify = sampling(TaskKind::Verify, family, false);
        assert_eq!(
            (verify.top_k, verify.seed),
            (1, Some(7)),
            "the verifier is greedy and seeded"
        );
        assert!(approx(verify.temperature, 0.0));
        let turn = sampling(TaskKind::DialogueTurn, family, false);
        assert!(approx(turn.temperature, 0.7));
        assert!(approx(turn.presence_penalty, if qwen { 1.0 } else { 0.0 }));
        assert!(approx(turn.repeat_penalty, if qwen { 1.0 } else { 1.1 }));
        let deep = sampling(TaskKind::DialogueTurn, family, true);
        let deep_presence = if matches!(family, ModelFamily::Qwen35 | ModelFamily::Qwen36) {
            1.5
        } else {
            0.0
        };
        assert!(approx(deep.presence_penalty, deep_presence), "{family:?}");
        assert!(deep.num_predict >= 4096);
        assert!(approx(deep.temperature, if qwen { 1.0 } else { 0.6 }));
        assert_eq!(
            sampling(TaskKind::DialoguePrefill, family, false).num_predict,
            1
        );
        for task in [
            TaskKind::Analyze,
            TaskKind::Rephrase,
            TaskKind::Gloss,
            TaskKind::Annotate,
            TaskKind::Ledger,
            TaskKind::Harvest,
            TaskKind::Critic,
        ] {
            for think in [false, true] {
                let s = sampling(task, family, think);
                assert!(
                    approx(s.presence_penalty, 0.0),
                    "{task:?} {family:?} think={think}"
                );
                assert_eq!(s.repeat_last_n, 64);
            }
        }
    }
}

#[test]
fn system_prompts_stay_within_budget() {
    let vocab: Vec<String> = Vec::new();
    let systems: Vec<(&str, String)> = vec![
        (
            "analyze",
            analyze::build(&input("x", &vocab, None), Vec::new()).messages[0]
                .content
                .clone(),
        ),
        (
            "rephrase",
            rephrase::build(&rephrase::Input {
                note: "x",
                kind: EntryKind::Thought,
                must_keep: Vec::new(),
                style: RefineStyle::Minimal,
                retry_issues: None,
            })
            .messages[0]
                .content
                .clone(),
        ),
        ("gloss", gloss::build("x", None).messages[0].content.clone()),
        (
            "verify",
            verify::build("x", "y").messages[0].content.clone(),
        ),
        (
            "annotate",
            annotate::build("x", &[]).messages[0].content.clone(),
        ),
        (
            "bears",
            cb_prompts::bears::build::<&str>("x", &[]).messages[0].content.clone(),
        ),
        (
            "harvest",
            harvest::build(&[], "").messages[0].content.clone(),
        ),
        (
            "ledger",
            ledger::build(&ledger::Ledger::default(), &[]).messages[0]
                .content
                .clone(),
        ),
        (
            "critic",
            critic::build("x", None).messages[0].content.clone(),
        ),
        (
            "seed_brief",
            seed_brief::build("x").messages[0].content.clone(),
        ),
    ];
    for (name, system) in &systems {
        let n = system.chars().count();
        assert!(n <= MAX_SYSTEM_CHARS, "{name}: {n} characters");
        assert!(!system.trim().is_empty());
        if *name == "seed_brief" {
            assert!(!system.contains("Answer with JSON"), "plain-text output");
        } else {
            assert!(
                system.contains("Answer with JSON"),
                "{name}: JSON tasks carry the marker"
            );
        }
    }
    let prefix: usize = catalog::prefix("", &[])
        .iter()
        .map(|m| m.content.chars().count())
        .sum();
    assert!(
        prefix <= MAX_CATALOG_PREFIX_CHARS,
        "catalog prefix: {prefix} characters"
    );
    for mode in DialogueMode::ALL {
        let n = COMMON_RULES.chars().count() + dialogue::spec(mode).system.chars().count();
        assert!(n <= MAX_DIALOGUE_SYSTEM_CHARS, "{mode:?}: {n} characters");
    }
}

/// A dialogue about a lesson says more about whose words are whose, and still leaves its room to what was said.
#[test]
fn the_rules_for_reading_together_stay_short() {
    let seed = "David Hume, A Treatise of Human Nature";
    for mode in DialogueMode::ALL {
        let system = dialogue::system_message(dialogue::spec(mode), dialogue::LESSON_SEED, seed, None);
        assert!(system.contains(dialogue::READING_RULES), "{mode:?}");
        let n = system.chars().count() - seed.len();
        assert!(n <= 3_400, "{mode:?}: {n} characters");
        let other = dialogue::system_message(dialogue::spec(mode), "selection", seed, None);
        assert!(!other.contains(dialogue::READING_RULES));
    }
}
