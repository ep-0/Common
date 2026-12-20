//! Golden renders of every prompt: messages, sampling, validation context and the schema the output is checked
//! against. Any change to a prompt's bytes shows up here (and must come with a version bump, §8.1).

use cb_prompts::dialogue::{self, GuideParts, OPENER_USER_TEXT, Opener};
use cb_prompts::{analyze, annotate, bears, critic, gloss, harvest, ledger, note, rephrase, seed_brief, verify};
use cb_types::{
    Challenge, CritiqueIssue, DialogueMode, EntryKind, Provenance, RefineStyle, StructuredOutput,
    TurnRole,
};

use crate::support::{assert_golden, render_request};

const NOTE: &str = "maybe the reason habits stick is that they are votes for who I want to be";
const QUOTE_NOTE: &str =
    "\u{201C}We are what we repeatedly do.\u{201D} \u{2014} Will Durant, The Story of Philosophy";

fn vocab() -> Vec<String> {
    ["habits", "identity", "writing"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
}

#[test]
fn analyze_combined() {
    let vocab = vocab();
    let input = analyze::Input {
        note: NOTE,
        kind_hint: Some((EntryKind::Thought, Provenance::Heuristic)),
        tag_vocab: &vocab,
        user_source: None,
    };
    let p = analyze::build(&input, vec!["self-help".into()]);
    assert_golden(
        "analyze_combined",
        &render_request(&p, Some(&analyze::Out::schema(&p.ctx))),
    );
}

#[test]
fn analyze_combined_user_kind_and_quote() {
    let input = analyze::Input {
        note: QUOTE_NOTE,
        kind_hint: Some((EntryKind::Quote, Provenance::User)),
        tag_vocab: &[],
        user_source: Some("Will Durant"),
    };
    let p = analyze::build(&input, Vec::new());
    assert_golden("analyze_combined_user_quote", &render_request(&p, None));
}

#[test]
fn analyze_split() {
    let vocab = vocab();
    let input = analyze::Input {
        note: NOTE,
        kind_hint: Some((EntryKind::Question, Provenance::Heuristic)),
        tag_vocab: &vocab,
        user_source: None,
    };
    let [kind, tags, queries] = analyze::build_split(&input, Vec::new());
    let mut out = render_request(&kind, Some(&analyze::KindPart::schema(&kind.ctx)));
    out.push_str("\n##########\n");
    out.push_str(&render_request(
        &tags,
        Some(&analyze::TagsPart::schema(&tags.ctx)),
    ));
    out.push_str("\n##########\n");
    out.push_str(&render_request(
        &queries,
        Some(&analyze::QueriesPart::schema(&queries.ctx)),
    ));
    assert_golden("analyze_split", &out);
}

#[test]
fn note_in_one_request() {
    let vocab = vocab();
    let p = note::build(
        &note::Input {
            note: NOTE,
            tag_vocab: &vocab,
            must_keep: &["votes".into()],
            style: RefineStyle::Clarify,
        },
        vec!["self-help".into()],
    );
    assert_golden("note", &render_request(&p, Some(&note::Out::schema(&p.ctx))));
}

#[test]
fn rephrase_first_attempt() {
    let p = rephrase::build(&rephrase::Input {
        note: "i think that maybe habits are kind of like votes, 3 a day at least, for the person i want to become",
        kind: EntryKind::Thought,
        must_keep: vec!["3".into(), "votes".into()],
        style: RefineStyle::Clarify,
        retry_issues: None,
    });
    assert_golden(
        "rephrase_first",
        &render_request(&p, Some(&rephrase::Out::schema(&p.ctx))),
    );
}

#[test]
fn rephrase_retry() {
    let p = rephrase::build(&rephrase::Input {
        note: "Is it true that habits never change who we are?",
        kind: EntryKind::Question,
        must_keep: vec!["never".into()],
        style: RefineStyle::Minimal,
        retry_issues: Some(vec![
            "dropped \"never\"".into(),
            "the question became a statement".into(),
        ]),
    });
    assert_golden("rephrase_retry", &render_request(&p, None));
}

#[test]
fn gloss() {
    let with_author = gloss::build("We are what we repeatedly do.", Some("Will Durant"));
    let without = gloss::build("We suffer more often in imagination than in reality.", None);
    let mut out = render_request(&with_author, Some(&gloss::Out::schema(&with_author.ctx)));
    out.push_str("\n##########\n");
    out.push_str(&render_request(&without, None));
    assert_golden("gloss", &out);
}

#[test]
fn verify() {
    let p = verify::build(
        "Habits might be votes for the person I want to become.",
        "Habits are votes for the person I want to become.",
    );
    assert_golden(
        "verify",
        &render_request(&p, Some(&verify::Out::schema(&p.ctx))),
    );
}

#[test]
fn annotate() {
    let items = [
        annotate::Item {
            id: "r1".into(),
            title: "Habits: A Repeat Performance",
            byline: "Wood, Neal (2007), Current Directions in Psychological Science".into(),
            snippet: "Habits are learned dispositions to repeat past responses, triggered by context cues.",
        },
        annotate::Item {
            id: "r2".into(),
            title: "Identity-based motivation",
            byline: "Oyserman (2015), Oxford Bibliographies".into(),
            snippet: "People act in identity-congruent ways.",
        },
    ];
    let p = annotate::build(NOTE, &items);
    assert_golden(
        "annotate",
        &render_request(&p, Some(&annotate::Out::schema(&p.ctx))),
    );
}

#[test]
fn bears() {
    let notes = [
        "Trust is built in drops and lost in buckets. \u{2014} Kevin Plank",
        "A promise I would keep anyway binds me to nothing.",
    ];
    let p = bears::build("Why keep a promise when breaking it would do more good?", &notes);
    assert_golden(
        "bears",
        &render_request(&p, Some(&bears::Out::schema(&p.ctx))),
    );
}

#[test]
fn harvest() {
    let turns = [
        (
            1,
            TurnRole::User,
            "Habits are votes for who I want to be.\n\n<guide>Mode: Socratic.</guide>",
        ),
        (2, TurnRole::Assistant, "What do you mean by a vote here?"),
        (3, TurnRole::Note, "a private note"),
        (
            4,
            TurnRole::User,
            "Each repetition is evidence I give myself about my identity.",
        ),
    ];
    let p = harvest::build(
        &turns,
        "Author's positions:\n- Author (turn 1): habits are votes",
    );
    assert_golden(
        "harvest",
        &render_request(&p, Some(&harvest::Out::schema(&p.ctx))),
    );
}

#[test]
fn ledger() {
    let previous = ledger::Ledger {
        user_positions: vec!["Author (turn 1): habits are votes for an identity".into()],
        current_focus: "what counts as a vote".into(),
        ..ledger::Ledger::default()
    };
    let folded = [
        (
            5,
            TurnRole::User,
            "A vote is any small act I choose deliberately.",
        ),
        (6, TurnRole::Assistant, "Is an unchosen habit a vote too?"),
    ];
    let p = ledger::build(&previous, &folded);
    let mut out = render_request(&p, Some(&ledger::Ledger::schema(&p.ctx)));
    out.push_str("\n##########\n");
    out.push_str(&previous.render());
    assert_golden("ledger", &out);
}

#[test]
fn critic() {
    let passage = "Habits shape us. Everyone knows this, so it needs no argument.";
    let plain = critic::build(passage, None);
    let focused = critic::build(passage, Some(CritiqueIssue::Support));
    let mut out = render_request(&plain, Some(&critic::Out::schema(&plain.ctx)));
    out.push_str("\n##########\n");
    out.push_str(&render_request(&focused, None));
    assert_golden("critic", &out);
}

#[test]
fn seed_brief() {
    let p =
        seed_brief::build("An essay on habit.\n\nIt argues that habits are votes for an identity.");
    assert_golden("seed_brief", &render_request(&p, None));
}

#[test]
fn dialogue_system_messages() {
    let mut out = String::new();
    for mode in DialogueMode::ALL {
        let spec = dialogue::spec(mode);
        out.push_str(&format!("===== {mode:?}\n"));
        out.push_str(&dialogue::system_message(spec, "thought", NOTE, None));
        out.push('\n');
    }
    out.push_str("===== Socratic with book, quote seed\n");
    out.push_str(&dialogue::system_message(
        dialogue::spec(DialogueMode::Socratic),
        "quote",
        QUOTE_NOTE,
        Some("[b1] Habits are learned dispositions (Wood, 2007)"),
    ));
    out.push_str("\n===== Open without seed\n");
    out.push_str(&dialogue::system_message(
        dialogue::spec(DialogueMode::Open),
        "thought",
        "",
        None,
    ));
    out.push('\n');
    assert_golden("dialogue_system", &out);
}

fn base_guide(phase: &dialogue::PhaseSpec) -> GuideParts<'_> {
    GuideParts {
        mode_switch: None,
        phase,
        move_spec: None,
        challenge: Challenge::Firm,
        steer: None,
        max_words: 60,
        lints: &[],
        turn: 1,
        record_note: None,
        book_change: None,
    }
}

#[test]
fn dialogue_guides() {
    let mut out = String::new();
    // The opening turn of every model-opened mode about a seed: the synthetic user turn's sent content.
    for mode in DialogueMode::ALL {
        let spec = dialogue::spec(mode);
        if spec.opener != Opener::Model {
            continue;
        }
        let g = GuideParts {
            move_spec: Some(&dialogue::OPENING_MOVE),
            max_words: spec.max_words.min(dialogue::OPENING_MAX_WORDS),
            ..base_guide(&spec.phases[0])
        };
        out.push_str(&format!(
            "===== opener {mode:?}\n{OPENER_USER_TEXT}\n\n{}\n",
            dialogue::render_guide(&g)
        ));
    }
    let socratic = dialogue::spec(DialogueMode::Socratic);
    let lints = vec!["You asked 2 questions; ask exactly one".to_owned()];
    let full = GuideParts {
        move_spec: Some(&socratic.phases[1].moves[2]),
        challenge: Challenge::Relentless,
        steer: Some("focus on sleep habits"),
        lints: &lints,
        turn: 7,
        record_note: Some("Earlier turns are summarized in <record>"),
        ..base_guide(&socratic.phases[1])
    };
    out.push_str(&format!("===== full\n{}\n", dialogue::render_guide(&full)));
    let book_on = GuideParts {
        book_change: Some(
            "[b1] Habits are learned dispositions (Wood, 2007)\n[b2] Identity drives action",
        ),
        ..base_guide(&socratic.phases[0])
    };
    out.push_str(&format!(
        "===== book on\n{}\n",
        dialogue::render_guide(&book_on)
    ));
    let book_off = GuideParts {
        book_change: Some(""),
        ..base_guide(&socratic.phases[0])
    };
    out.push_str(&format!(
        "===== book off\n{}\n",
        dialogue::render_guide(&book_off)
    ));
    let devils = dialogue::spec(DialogueMode::DevilsAdvocate);
    let switch = GuideParts {
        mode_switch: Some(devils),
        challenge: Challenge::Gentle,
        max_words: devils.max_words,
        ..base_guide(&devils.phases[0])
    };
    out.push_str(&format!(
        "===== mode switch\n{}\n",
        dialogue::render_guide(&switch)
    ));
    let taken_up = GuideParts {
        move_spec: Some(&dialogue::TAKE_UP_MOVE),
        max_words: dialogue::OPENING_MAX_WORDS,
        ..switch
    };
    out.push_str(&format!(
        "===== mode switch, the AI goes first\n{}\n",
        dialogue::render_guide(&taken_up)
    ));
    let open = dialogue::spec(DialogueMode::Open);
    let single = GuideParts {
        max_words: open.max_words,
        ..base_guide(&open.phases[0])
    };
    out.push_str(&format!(
        "===== single phase\n{}\n",
        dialogue::render_guide(&single)
    ));
    out.push_str(&format!("===== continue\n{}\n", dialogue::CONTINUE_GUIDE));
    let line = "A heap that lost its name with one grain would lose it by counting, not by looking.";
    let passage = "A heap is nothing over and above its grains.";
    let findings = ["Ask only one question".to_owned()];
    let against = "The author speaks of one heap, not of all heaps.";
    out.push_str(&format!("===== lines\n{}\n{}\n", dialogue::LINES_GUIDE, dialogue::lines_schema()));
    out.push_str(&format!("===== line\n{}\n", dialogue::line_guide(line)));
    out.push_str(&format!("===== notes\n{}\n", dialogue::notes_guide("The word \"heap\" is vague. So is \"grain\".")));
    for m in dialogue::objection_messages(passage, "Then no heap exists.", "Which heap do you mean?") {
        out.push_str(&format!("===== objection, {:?}\n{}\n", m.role, m.content));
    }
    out.push_str(&format!("===== rewrite\n{}\n", dialogue::rewrite_guide(Some(against), &findings)));
    out.push_str(&format!("===== rewrite, it holds\n{}\n", dialogue::rewrite_guide(None, &findings)));
    assert_golden("dialogue_guides", &out);
}
