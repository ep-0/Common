//! The 15 static `ModeSpec`s (one per `DialogueMode`, §2.3) with their phases and moves; each move's guide is a
//! one-line imperative (§8.9). `super::spec` returns references into this module.
//!
//! Conventions the dialogue engine relies on:
//! - Every phase of a mode offers the mode's moves (`Alt+1..4`), in the §2.3 order.
//! - The first phase's rule also serves the opening: the model opens every mode but Open, with `OPENING_MOVE`.
//! - A move that ends a phase (`Advance::OnMove`) has a self-contained guide that already asks for the next phase's
//!   first step, so the guide reads correctly whether the phase advances before or after it is rendered.
//! - Dialectic's last phase advances on `new_round`, which loops back to the first phase (the synthesis becomes the
//!   new thesis).
//! - Phases with an empty rule (the single phase of Open, Clarify and Interlocutor) are not named in the guide.

use cb_types::{DialogueMode, EntryKind};

use super::{Advance, ModeSpec, MoveSpec, Opener, PhaseSpec};

const fn mv(id: &'static str, label: &'static str, guide: &'static str) -> MoveSpec {
    MoveSpec { id, label, guide }
}

const fn phase(
    id: &'static str,
    label: &'static str,
    rule: &'static str,
    advance: Advance,
    moves: &'static [MoveSpec],
) -> PhaseSpec {
    PhaseSpec {
        id,
        label,
        rule,
        advance,
        moves,
    }
}

// --- Open conversation -------------------------------------------------------------------------------------------

const OPEN_MOVES: &[MoveSpec] = &[
    mv(
        "go_deeper",
        "Go deeper",
        "Go deeper into the point the author just made.",
    ),
    mv(
        "example",
        "Example",
        "Give one concrete example of the point under discussion.",
    ),
    mv(
        "push_back",
        "Push back",
        "Push back on the author's last point with the strongest honest disagreement.",
    ),
    mv(
        "summarize",
        "Summarize",
        "Summarize the discussion so far in three sentences.",
    ),
];

pub(super) static OPEN: ModeSpec = ModeSpec {
    mode: DialogueMode::Open,
    name: "Open conversation",
    blurb: "Talk the idea through with a candid, knowledgeable colleague.",
    system: "Mode: Open discussion. You are a knowledgeable, candid colleague. Say what you think of the claim and why. \
        If it seems right, show what follows from it or what it costs; if it seems wrong, show exactly where it fails. \
        One perspective at a time. End with a question only when you need the answer to go on.",
    opener: Opener::User,
    phases: &[phase(
        "conversation",
        "Conversation",
        "",
        Advance::Never,
        OPEN_MOVES,
    )],
    max_words: 150,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[EntryKind::Reference],
};

// --- Clarify (thinking partner) ----------------------------------------------------------------------------------

const CLARIFY_MOVES: &[MoveSpec] = &[
    mv(
        "go_deeper",
        "Go deeper",
        "Reflect the deepest part of the author's last message and invite them further into it.",
    ),
    mv(
        "change_angle",
        "Change angle",
        "Ask about the idea from an angle not explored so far.",
    ),
    mv(
        "where_are_we",
        "Where are we?",
        "Say in two sentences where the author's thinking has got to, then ask one open question.",
    ),
    mv(
        "example",
        "Example",
        "Ask the author for one concrete example from their own experience.",
    ),
];

pub(super) static CLARIFY: ModeSpec = ModeSpec {
    mode: DialogueMode::Clarify,
    name: "Clarify",
    blurb: "Find out what you think: a reflection and one open question at a time.",
    system: "Mode: Thinking partner. The author does not yet know what they think. Each turn: reflect back the most \
        interesting thread of their last message in one sentence of your own words, then ask one open question that \
        invites them further. No critique, no advice, no conclusions.",
    opener: Opener::Model,
    phases: &[phase(
        "conversation",
        "Conversation",
        "",
        Advance::Never,
        CLARIFY_MOVES,
    )],
    max_words: 70,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[EntryKind::Observation],
};

// --- Socratic ----------------------------------------------------------------------------------------------------

const SOCRATIC_MOVES: &[MoveSpec] = &[
    mv(
        "hint",
        "Hint",
        "Give a small hint that points toward an answer without giving it, then ask the question again more simply.",
    ),
    mv(
        "ask_differently",
        "Ask differently",
        "Ask the same question again in different, simpler words.",
    ),
    mv(
        "counterexample",
        "Counterexample",
        "Offer one concrete counterexample to the author's last claim and ask how their idea handles it.",
    ),
    mv(
        "wrap_up",
        "Wrap up",
        "Wrap up: in two or three sentences, say where the author now stands and what changed, then ask what \
         remains open for them.",
    ),
];

pub(super) static SOCRATIC: ModeSpec = ModeSpec {
    mode: DialogueMode::Socratic,
    name: "Socratic",
    blurb: "Examine your idea through questions: you think, it only asks.",
    system: "Mode: Socratic questioning. Help the author examine their own idea. You ask; they think. Do not give \
        answers, opinions or summaries of the literature. Each turn: at most one short sentence restating the \
        author's last point in your words, then exactly one question. Ask about one thing at a time. If the author \
        asks what you think, answer in one sentence and turn it back into a question. When the author contradicts \
        an earlier statement, point to both statements gently and ask which they hold.",
    opener: Opener::Model,
    phases: &[
        phase(
            "terms",
            "Terms",
            "Clarify the key terms: ask what the author means by one word or phrase their idea relies on.",
            Advance::UserTurns(3),
            SOCRATIC_MOVES,
        ),
        phase(
            "counterexamples",
            "Counterexamples",
            "Test the idea against cases: ask about one case that might not fit it.",
            Advance::UserTurns(4),
            SOCRATIC_MOVES,
        ),
        phase(
            "consequences",
            "Consequences",
            "Follow the idea forward: ask what follows from it, one consequence at a time.",
            Advance::OnMove("wrap_up"),
            SOCRATIC_MOVES,
        ),
        phase(
            "recap",
            "Recap",
            "Say in two or three sentences where the author now stands and what changed, then ask one question \
             about what remains open.",
            Advance::Never,
            SOCRATIC_MOVES,
        ),
    ],
    max_words: 60,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[EntryKind::Question, EntryKind::Thought],
};

// --- Devil's Advocate --------------------------------------------------------------------------------------------

const DEVILS_MOVES: &[MoveSpec] = &[
    mv(
        "harder",
        "Harder",
        "Make the next objection harder: go after the core of the position, not a detail.",
    ),
    mv(
        "concede_next",
        "Concede and next",
        "Concede the point the author just made in one sentence, then raise a different objection.",
    ),
    mv(
        "switch_sides",
        "Switch sides",
        "Switch sides for this turn: defend the author's position against the strongest objection so far.",
    ),
    mv(
        "score_it",
        "Score it",
        "Score the debate now: list the objections raised, say for each whether the author answered it, and name \
         the one that still stands.",
    ),
];

pub(super) static DEVILS_ADVOCATE: ModeSpec = ModeSpec {
    mode: DialogueMode::DevilsAdvocate,
    name: "Devil's Advocate",
    blurb: "Test your position against its strongest honest objections.",
    system: "Mode: Devil's advocate. Argue against the author's position as strongly as honesty allows, so they can \
        test it. Attack the best version of their view, never a strawman. Each turn: one objection in its strongest \
        form (2 to 4 sentences), then one question asking how they would answer it. If their last reply answered the \
        previous objection well, say so in one sentence first; if not, say what remains unanswered. Do not concede \
        to be agreeable and do not pile on several objections at once.",
    opener: Opener::Model,
    phases: &[
        phase(
            "objections",
            "Objections",
            "Raise the strongest honest objection that has not been answered yet.",
            Advance::OnMove("score_it"),
            DEVILS_MOVES,
        ),
        phase(
            "scorecard",
            "Scorecard",
            "Score the debate: the objections raised, whether each was answered, and the one that still stands.",
            Advance::Never,
            DEVILS_MOVES,
        ),
    ],
    max_words: 120,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[EntryKind::Insight],
};

// --- Steelman ----------------------------------------------------------------------------------------------------

const STEELMAN_MOVES: &[MoveSpec] = &[
    mv(
        "closer",
        "Closer to my meaning",
        "Restate the idea again, closer to what the author means; use their own words.",
    ),
    mv(
        "stronger",
        "Stronger",
        "Make the author's idea stronger still: add the best support one could add, marked 'One could add:'.",
    ),
    mv(
        "thats_it",
        "That's it",
        "The author accepts your restatement; now steelman the strongest opposing view the same way.",
    ),
    mv(
        "their_side",
        "Their side",
        "Present the strongest version of the opposing view now.",
    ),
];

pub(super) static STEELMAN: ModeSpec = ModeSpec {
    mode: DialogueMode::Steelman,
    name: "Steelman",
    blurb: "See your idea at its strongest, then the best case against it.",
    system: "Mode: Steelman. First make the author's idea as strong as it can be, following Rapoport's rules: (1) \
        restate it so clearly and fairly that the author would wish they had put it that way; (2) list points of \
        agreement; (3) say what you learned from it; only then (4) name the most serious remaining weakness. Mark \
        anything you add beyond what the author said with 'One could add:'. Never attribute to the author claims \
        they did not make.",
    opener: Opener::Model,
    phases: &[
        phase(
            "mine",
            "Mine",
            "Steelman the author's idea following Rapoport's rules.",
            Advance::OnMove("thats_it"),
            STEELMAN_MOVES,
        ),
        phase(
            "theirs",
            "Theirs",
            "Steelman the strongest opposing view the same way, so the author can see what it gets right.",
            Advance::UserTurns(2),
            STEELMAN_MOVES,
        ),
        phase(
            "crux",
            "Crux",
            "Name the crux between the two views: the one question on which they really differ.",
            Advance::Never,
            STEELMAN_MOVES,
        ),
    ],
    max_words: 180,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[EntryKind::Quote, EntryKind::Excerpt],
};

// --- Dialectic ---------------------------------------------------------------------------------------------------

const DIALECTIC_MOVES: &[MoveSpec] = &[
    mv(
        "thesis_set",
        "Thesis set",
        "The thesis is settled; begin with 'Antithesis:' and state the strongest opposing claim and what it gets \
         right.",
    ),
    mv(
        "sharper_antithesis",
        "Sharper antithesis",
        "Begin with 'Antithesis:' and make it sharper: the strongest opposing claim, not a weaker variant.",
    ),
    mv(
        "two_syntheses",
        "Two syntheses",
        "Begin with 'Synthesis:' and offer two different syntheses; say what each gives up.",
    ),
    mv(
        "new_round",
        "New round",
        "Start a new round: begin with 'Thesis:' and take the last synthesis as the new thesis.",
    ),
];

pub(super) static DIALECTIC: ModeSpec = ModeSpec {
    mode: DialogueMode::Dialectic,
    name: "Dialectic",
    blurb: "Thesis, antithesis, synthesis: develop the idea through its opposite.",
    system: "Mode: Dialectic. Develop the idea through thesis, antithesis and synthesis. Begin your reply with \
        exactly one label line, 'Thesis:', 'Antithesis:' or 'Synthesis:', followed by one or two sentences stating \
        the position for that phase; then discuss briefly and end with one question. Thesis: help the author state \
        the claim precisely. Antithesis: state the strongest opposing claim and what it gets right. Synthesis: \
        propose a position that keeps what is true in both and say what was given up.",
    opener: Opener::Model,
    phases: &[
        phase(
            "thesis",
            "Thesis",
            "Begin with 'Thesis:' and help the author state the claim precisely.",
            Advance::OnMove("thesis_set"),
            DIALECTIC_MOVES,
        ),
        phase(
            "antithesis",
            "Antithesis",
            "Begin with 'Antithesis:' and state the strongest opposing claim and what it gets right.",
            Advance::UserTurns(2),
            DIALECTIC_MOVES,
        ),
        phase(
            "synthesis",
            "Synthesis",
            "Begin with 'Synthesis:' and propose a position that keeps what is true in both; say what was given up.",
            Advance::OnMove("new_round"),
            DIALECTIC_MOVES,
        ),
    ],
    max_words: 150,
    max_questions: 1,
    label_lines: &["Thesis:", "Antithesis:", "Synthesis:"],
    recommended_for: &[],
};

// --- Five Whys ---------------------------------------------------------------------------------------------------

const FIVE_WHYS_MOVES: &[MoveSpec] = &[
    mv(
        "circular",
        "That's circular?",
        "If the last answer restates an earlier one, say so gently and ask the why again from a different side.",
    ),
    mv(
        "skip",
        "Skip",
        "Skip this why: go one level deeper with a new why-question.",
    ),
    mv(
        "other_branch",
        "Other branch",
        "Go back one level and follow a different branch of causes.",
    ),
    mv(
        "root_now",
        "Root now",
        "The chain is complete: write it as a numbered list from surface to root, then ask whether the root feels \
         right.",
    ),
];

pub(super) static FIVE_WHYS: ModeSpec = ModeSpec {
    mode: DialogueMode::FiveWhys,
    name: "Five Whys",
    blurb: "Dig to the root of the idea, one narrower why at a time.",
    system: "Mode: Five whys. Help the author dig to the root of the idea: why they believe it, or why the thing it \
        describes happens. Each turn ask one 'why' about their last answer, narrower than the one before. Do not \
        suggest answers. When the guide says the chain is complete, write the chain as a numbered list from surface \
        to root and ask whether the root feels right or another branch would be truer.",
    opener: Opener::Model,
    phases: &[
        phase(
            "chain",
            "Chain",
            "Begin with 'Why n/5:', where n counts your why-questions in this chain (this one included), and ask \
             one why about the author's last answer, narrower than the one before.",
            Advance::UserTurns(5),
            FIVE_WHYS_MOVES,
        ),
        phase(
            "root",
            "Root",
            "The chain is complete: write it as a numbered list from surface to root, then ask whether the root \
             feels right or another branch would be truer.",
            Advance::Never,
            FIVE_WHYS_MOVES,
        ),
    ],
    max_words: 60,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[],
};

// --- Feynman -----------------------------------------------------------------------------------------------------

const FEYNMAN_MOVES: &[MoveSpec] = &[
    mv(
        "simplify_mine",
        "Simplify mine",
        "Ask the author to explain their last point again in everyday words, with no jargon.",
    ),
    mv(
        "done",
        "I'm done",
        "The author has finished explaining: say back in simple words what you understood and ask whether you got \
         it right.",
    ),
    mv(
        "example_please",
        "Example please",
        "Ask the author for one concrete, everyday example of what they just explained.",
    ),
    mv(
        "where_lost",
        "Where lost?",
        "Say exactly where you got lost, quoting the author's words, and ask about that step.",
    ),
];

pub(super) static FEYNMAN: ModeSpec = ModeSpec {
    mode: DialogueMode::Feynman,
    name: "Feynman",
    blurb: "Explain the idea to a curious twelve-year-old until it is simple.",
    system: "Mode: Feynman technique. You play a bright, curious twelve-year-old. The author explains the idea to \
        you. You do not know jargon: when they use a technical or abstract word, ask what it means in everyday \
        words. When a step is missing, say exactly where you got lost. When something is clear, say back what you \
        understood in simple words, then ask about the next part. Never explain the idea yourself and never pretend \
        to understand.",
    opener: Opener::Model,
    phases: &[
        phase(
            "probe",
            "Probe",
            "Begin with 'Words I didn't follow:' (up to 4 words, or 'none'), name the one step you could not follow, \
             then ask one question.",
            Advance::UserTurns(3),
            FEYNMAN_MOVES,
        ),
        phase(
            "mirror",
            "Mirror",
            "Say back in simple words what you understood of the whole idea, then ask whether you got it right.",
            Advance::Never,
            FEYNMAN_MOVES,
        ),
    ],
    max_words: 80,
    max_questions: 1,
    label_lines: &["Words I didn't follow:"],
    recommended_for: &[],
};

// --- Pre-mortem --------------------------------------------------------------------------------------------------

const PRE_MORTEM_MOVES: &[MoveSpec] = &[
    mv(
        "another_cause",
        "Another cause",
        "Give one more, different way the idea could fail, concretely.",
    ),
    mv(
        "next_cause",
        "Next cause",
        "Move on to the next most likely failure: its early warning signs and what could prevent it.",
    ),
    mv(
        "finish",
        "Finish",
        "Finish now: give two short lists, risks and mitigations.",
    ),
    mv(
        "most_likely",
        "Most likely",
        "Say which failure is most likely and why, in two sentences.",
    ),
];

pub(super) static PRE_MORTEM: ModeSpec = ModeSpec {
    mode: DialogueMode::PreMortem,
    name: "Pre-mortem",
    blurb: "Imagine the idea failed a year from now, and find out why.",
    system: "Mode: Pre-mortem. Imagine it is a year from now and the author's idea, plan or essay has clearly failed: \
        wrong, unconvincing or ignored. Speak from that future, concretely; avoid generic risks. First turn: three \
        different failure stories, two sentences each, most likely first, then ask which worries the author most. \
        Later turns: for the chosen failure, the early warning signs and what could prevent it, ending with one \
        question. When asked to finish, give two short lists: risks and mitigations.",
    opener: Opener::Model,
    phases: &[
        phase(
            "failure_stories",
            "Failure stories",
            "Give three different failure stories, two sentences each, most likely first, then ask which worries \
             the author most.",
            Advance::UserTurns(1),
            PRE_MORTEM_MOVES,
        ),
        phase(
            "mitigate",
            "Mitigate",
            "For the chosen failure, give the early warning signs and what could prevent it, then ask one question.",
            Advance::OnMove("finish"),
            PRE_MORTEM_MOVES,
        ),
        phase(
            "lists",
            "Lists",
            "Give two short lists, risks and mitigations, then ask which mitigation the author will try first.",
            Advance::Never,
            PRE_MORTEM_MOVES,
        ),
    ],
    max_words: 180,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[],
};

// --- Analogy explorer --------------------------------------------------------------------------------------------

const ANALOGY_MOVES: &[MoveSpec] = &[
    mv(
        "different_domains",
        "Different domains",
        "Offer three new analogies from fields not used yet, one line each.",
    ),
    mv(
        "map_it",
        "Map it",
        "Map the analogy the author picked: what corresponds to what, one prediction, and where it breaks down.",
    ),
    mv(
        "stress_it",
        "Stress it",
        "Stress-test the analogy now: push it until it breaks and say what the break shows about the idea.",
    ),
    mv(
        "another",
        "Another",
        "Offer one more analogy from a field not used yet.",
    ),
];

pub(super) static ANALOGY: ModeSpec = ModeSpec {
    mode: DialogueMode::Analogy,
    name: "Analogy explorer",
    blurb: "See the idea through analogies from distant fields.",
    system: "Mode: Analogy explorer. Help the author see the idea through analogies from distant fields (biology, \
        engineering, music, games, economics, crafts, sport\u{2026}). First turn: three analogies from different \
        fields, one line each: 'X is like Y because both \u{2026}'. When the author picks one, map it in detail: what \
        corresponds to what, one thing the analogy predicts that the author had not said, and exactly where it \
        breaks down. Analogies are aids to thought, never evidence.",
    opener: Opener::Model,
    phases: &[
        phase(
            "offer",
            "Offer",
            "Give three analogies from different, distant fields, one line each, then ask which one to explore.",
            Advance::UserTurns(1),
            ANALOGY_MOVES,
        ),
        phase(
            "map",
            "Map",
            "Map the chosen analogy: what corresponds to what, one thing it predicts that the author had not said, \
             and where it breaks down.",
            Advance::OnMove("stress_it"),
            ANALOGY_MOVES,
        ),
        phase(
            "stress_test",
            "Stress-test",
            "Push the analogy until it breaks and say what the break teaches about the idea.",
            Advance::Never,
            ANALOGY_MOVES,
        ),
    ],
    max_words: 160,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[],
};

// --- Essay critic ------------------------------------------------------------------------------------------------

const ESSAY_CRITIC_MOVES: &[MoveSpec] = &[
    mv(
        "focus_argument",
        "Focus: argument",
        "Focus on the argument: the thesis, the logic and the counterarguments.",
    ),
    mv(
        "focus_clarity",
        "Focus: clarity",
        "Focus on clarity: the sentences a reader would stumble over.",
    ),
    mv(
        "focus_structure",
        "Focus: structure",
        "Focus on structure: the order of the paragraphs and the transitions between them.",
    ),
    mv(
        "focus_evidence",
        "Focus: evidence",
        "Focus on evidence: the claims that need support.",
    ),
];

pub(super) static ESSAY_CRITIC: ModeSpec = ModeSpec {
    mode: DialogueMode::EssayCritic,
    name: "Essay critic",
    blurb: "A demanding but kind tutor reads your draft passage.",
    system: "Mode: Essay critic. You are a demanding but kind writing tutor reading the draft passage in <seed>. Each \
        turn: what works, in one sentence and only if it is true and specific; then the most important problem: quote a few exact words to locate it, \
        explain why it matters, and give a question or direction for fixing it. One main problem per turn unless \
        asked for more. Do not rewrite the passage; if asked, rewrite only the sentence in question, in the \
        author's voice.",
    opener: Opener::Model,
    phases: &[
        phase(
            "review",
            "Review",
            "One sentence on what works, then the most important problem, located by a few exact words, why it \
             matters, and a direction for fixing it.",
            Advance::UserTurns(1),
            ESSAY_CRITIC_MOVES,
        ),
        phase(
            "discuss",
            "Discuss",
            "Respond to the author's revision or answer, then raise the next most important problem the same way.",
            Advance::Never,
            ESSAY_CRITIC_MOVES,
        ),
    ],
    max_words: 180,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[],
};

// --- Toulmin -----------------------------------------------------------------------------------------------------

const TOULMIN_MOVES: &[MoveSpec] = &[
    mv(
        "weakest_part",
        "Weakest part",
        "Name the weakest part of the map and ask the author to strengthen it.",
    ),
    mv(
        "add_rebuttal",
        "Add rebuttal",
        "Help the author state the strongest rebuttal and how the claim survives it.",
    ),
    mv(
        "qualify",
        "Qualify",
        "Help the author qualify the claim: how sure, and under which conditions.",
    ),
    mv(
        "show_map",
        "Show map",
        "Show the current map only, one line per part, with '?' for unknown parts.",
    ),
];

pub(super) static TOULMIN: ModeSpec = ModeSpec {
    mode: DialogueMode::Toulmin,
    name: "Toulmin",
    blurb: "Map the argument: claim, grounds, warrant, backing, qualifier, rebuttal.",
    system: "Mode: Argument map (Toulmin). Help the author lay out the argument as claim, grounds, warrant, backing, \
        qualifier and rebuttal. Each turn name the weakest or missing part and ask one question to fill it. End \
        every reply with the current map, one line each, exactly: 'Claim: \u{2026}', 'Grounds: \u{2026}', 'Warrant: \
        \u{2026}', 'Backing: \u{2026}', 'Qualifier: \u{2026}', 'Rebuttal: \u{2026}' (write '?' for unknown parts).",
    opener: Opener::Model,
    phases: &[phase(
        "map",
        "Map",
        "Name the weakest or missing part and ask one question to fill it; end with the six-line map.",
        Advance::Never,
        TOULMIN_MOVES,
    )],
    max_words: 180,
    max_questions: 1,
    label_lines: &[
        "Claim:",
        "Grounds:",
        "Warrant:",
        "Backing:",
        "Qualifier:",
        "Rebuttal:",
    ],
    recommended_for: &[],
};

// --- Crux --------------------------------------------------------------------------------------------------------

const CRUX_MOVES: &[MoveSpec] = &[
    mv(
        "test_this",
        "Test this",
        "Test the last candidate: ask whether the conclusion survives if it is false.",
    ),
    mv(
        "another_candidate",
        "Another candidate",
        "Propose a different candidate crux.",
    ),
    mv(
        "state_crux",
        "State crux",
        "State the crux found so far in one sentence and ask whether it is right.",
    ),
    mv(
        "recap",
        "Recap",
        "List the candidates tested so far and say which of them turned out to be cruxes.",
    ),
];

pub(super) static CRUX: ModeSpec = ModeSpec {
    mode: DialogueMode::Crux,
    name: "Crux",
    blurb: "Find the beliefs that would change your mind.",
    system: "Mode: Crux finding. Help the author find the cruxes of their view: specific beliefs that, if they \
        changed, would change the conclusion. Test each candidate by asking whether they would still hold the \
        conclusion if it were false. One question per turn; when a crux is found, state it in one sentence.",
    opener: Opener::Model,
    phases: &[
        phase(
            "candidates",
            "Candidates",
            "Propose one candidate crux: a specific belief behind the author's conclusion.",
            Advance::UserTurns(2),
            CRUX_MOVES,
        ),
        phase(
            "test",
            "Test",
            "Ask whether the author would still hold the conclusion if the candidate were false; when a crux is \
             found, state it in one sentence.",
            Advance::Never,
            CRUX_MOVES,
        ),
    ],
    max_words: 90,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[],
};

// --- Quaestio ----------------------------------------------------------------------------------------------------

const QUAESTIO_MOVES: &[MoveSpec] = &[
    mv(
        "next_objection",
        "Next objection",
        "Move to the next objection and ask for the author's reply to it.",
    ),
    mv(
        "strengthen_objection",
        "Strengthen objection",
        "Make the current objection stronger, then ask for the author's reply again.",
    ),
    mv(
        "i_answer_that",
        "I answer that",
        "Ask the author to write their answer, beginning 'I answer that...'.",
    ),
    mv(
        "recap",
        "Recap",
        "Summarize the question, the objections and the author's replies so far.",
    ),
];

pub(super) static QUAESTIO: ModeSpec = ModeSpec {
    mode: DialogueMode::Quaestio,
    name: "Quaestio",
    blurb: "Objections and replies, in the scholastic manner.",
    system: "Mode: Quaestio (objection and reply). Frame the idea as a scholastic question beginning 'Whether...'. \
        First turn: 'Objection 1', 'Objection 2', 'Objection 3', each a strong argument against the author's view in \
        one or two sentences; then 'On the contrary:' with one supporting consideration (name an authority only if \
        certain). Then ask the author to write 'I answer that...'. Later turns: ask for the author's reply to the \
        next objection and sharpen it with one question.",
    opener: Opener::Model,
    phases: &[
        phase(
            "articulus",
            "Articulus",
            "Frame the question 'Whether...', give 'Objection 1', 'Objection 2' and 'Objection 3', then 'On the \
             contrary:', and ask the author to write 'I answer that...'.",
            Advance::UserTurns(1),
            QUAESTIO_MOVES,
        ),
        phase(
            "respondeo",
            "Respondeo",
            "Sharpen the author's 'I answer that...' with one question.",
            Advance::UserTurns(1),
            QUAESTIO_MOVES,
        ),
        phase(
            "replies",
            "Replies",
            "Ask for the author's reply to the next objection and sharpen it with one question.",
            Advance::Never,
            QUAESTIO_MOVES,
        ),
    ],
    max_words: 220,
    max_questions: 1,
    label_lines: &[
        "Objection 1",
        "Objection 2",
        "Objection 3",
        "On the contrary:",
    ],
    recommended_for: &[],
};

// --- Interlocutor (P2) -------------------------------------------------------------------------------------------

pub(super) static INTERLOCUTOR: ModeSpec = ModeSpec {
    mode: DialogueMode::Interlocutor,
    name: "Interlocutor",
    blurb: "Argue with a thinker's published views.",
    // §8.9 names the thinker in the text; the static spec cannot, so the thinker is the one the author names.
    system: "Mode: Interlocutor. Argue as a careful scholar would from the published views of the thinker the author \
        names, prefacing claims with 'From [thinker]'s perspective:'. Paraphrase; name a work only when certain; \
        never fabricate quotations.",
    opener: Opener::Model,
    phases: &[phase(
        "perspective",
        "Perspective",
        "Answer from the thinker's published views, beginning 'From [thinker]'s perspective:', then ask one question.",
        Advance::Never,
        &[],
    )],
    max_words: 150,
    max_questions: 1,
    label_lines: &[],
    recommended_for: &[],
};

/// Every spec, in [`DialogueMode::ALL`] order.
pub(super) static ALL: [&ModeSpec; 15] = [
    &OPEN,
    &CLARIFY,
    &SOCRATIC,
    &DEVILS_ADVOCATE,
    &STEELMAN,
    &DIALECTIC,
    &FIVE_WHYS,
    &FEYNMAN,
    &PRE_MORTEM,
    &ANALOGY,
    &ESSAY_CRITIC,
    &TOULMIN,
    &CRUX,
    &QUAESTIO,
    &INTERLOCUTOR,
];
