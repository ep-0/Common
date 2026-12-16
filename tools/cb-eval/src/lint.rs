//! The §8.9 dialogue reply lints, as the eval counts them: more than one question in a Socratic or Clarify reply; a
//! missing label line (Dialectic, Quaestio's opening, Feynman's probe phase); missing Toulmin map lines; a reply more
//! than 50% over its word cap; "great question"-style flattery.
//!
//! cb-dialogue owns the app's `lint_reply` (and cb-eval does not depend on it, §3.2); these rules follow the same
//! §8.9 list so the dialogue lint rate measures how often a mode's reply would tighten the next guide. Each finding
//! is phrased as a guide sentence, the way the app carries lints into the next `<guide>`.

use cb_prompts::dialogue::ModeSpec;
use cb_types::DialogueMode;

/// A reply may exceed its word cap by this factor before it is linted (§8.9: "more than 50% over the word cap").
pub const OVER_CAP_FACTOR: f64 = 1.5;

/// Flattery openers the lint looks for (lowercase; matched as whole phrases).
const FLATTERY: [&str; 12] = [
    "great question",
    "good question",
    "excellent question",
    "fantastic question",
    "wonderful question",
    "what a great",
    "what a fascinating",
    "great point",
    "excellent point",
    "brilliant point",
    "i love this question",
    "i love that question",
];

/// One lint finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lint {
    /// More than `max_questions` questions in a Socratic or Clarify reply.
    TooManyQuestions { found: usize, max: u32 },
    /// The label line the mode or phase asks for is missing.
    MissingLabel,
    /// Some of Toulmin's six map lines are missing.
    MissingMapLines { missing: usize },
    /// More than 50% over the word cap.
    OverCap { words: usize, cap: u32 },
    /// "Great question"-style flattery.
    Flattery,
}

impl Lint {
    /// The finding as the sentence the next guide carries.
    pub fn guide_text(&self) -> String {
        match self {
            Lint::TooManyQuestions { max, .. } => {
                format!("Ask at most {max} question; your last reply asked more")
            }
            Lint::MissingLabel => "Start with the label line this phase asks for".to_owned(),
            Lint::MissingMapLines { .. } => {
                "End with all six map lines: Claim, Grounds, Warrant, Backing, Qualifier, Rebuttal".to_owned()
            }
            Lint::OverCap { cap, .. } => format!("Your last reply was too long; stay under {cap} words"),
            Lint::Flattery => "Do not praise the question; answer it".to_owned(),
        }
    }
}

/// Lints one reply of `spec`'s mode, written in phase `phase_index` (0-based) with a cap of `max_words`.
pub fn lint_reply(spec: &ModeSpec, phase_index: usize, max_words: u32, reply: &str) -> Vec<Lint> {
    let mut out = Vec::new();
    if matches!(spec.mode, DialogueMode::Socratic | DialogueMode::Clarify) {
        let found = count_questions(reply);
        if found > spec.max_questions as usize {
            out.push(Lint::TooManyQuestions {
                found,
                max: spec.max_questions,
            });
        }
    }
    match spec.mode {
        DialogueMode::Dialectic => {
            // Exactly one label line, at the start of the reply.
            if !first_line_starts_with_any(reply, spec.label_lines) {
                out.push(Lint::MissingLabel);
            }
        }
        DialogueMode::Quaestio if phase_index == 0 => {
            // The opening article: every objection and the sed contra.
            if spec.label_lines.iter().any(|l| !has_line_starting_with(reply, l)) {
                out.push(Lint::MissingLabel);
            }
        }
        DialogueMode::Feynman if phase_index == 0 => {
            if !first_line_starts_with_any(reply, spec.label_lines) {
                out.push(Lint::MissingLabel);
            }
        }
        DialogueMode::Toulmin => {
            let missing = spec
                .label_lines
                .iter()
                .filter(|l| !has_line_starting_with(reply, l))
                .count();
            if missing > 0 {
                out.push(Lint::MissingMapLines { missing });
            }
        }
        _ => {}
    }
    let words = reply.split_whitespace().count();
    if words as f64 > f64::from(max_words) * OVER_CAP_FACTOR {
        out.push(Lint::OverCap {
            words,
            cap: max_words,
        });
    }
    if is_flattery(reply) {
        out.push(Lint::Flattery);
    }
    out
}

/// Questions in `text`: runs of `?` (ASCII or full-width) count once each, so "Really??" is one question.
pub fn count_questions(text: &str) -> usize {
    let mut count = 0;
    let mut in_run = false;
    for c in text.chars() {
        let q = matches!(c, '?' | '\u{ff1f}');
        if q && !in_run {
            count += 1;
        }
        in_run = q;
    }
    count
}

/// Lowercased with Markdown emphasis and leading list markers removed, for label matching.
fn plain_line(line: &str) -> String {
    line.trim()
        .trim_start_matches(['-', '*', '#', '>', ' '])
        .replace("**", "")
        .replace('_', " ")
        .replace('\u{2019}', "'")
        .trim()
        .to_lowercase()
}

fn label_key(label: &str) -> String {
    label.trim().to_lowercase()
}

fn first_line_starts_with_any(reply: &str, labels: &[&str]) -> bool {
    reply
        .lines()
        .map(plain_line)
        .find(|l| !l.is_empty())
        .is_some_and(|first| labels.iter().any(|l| first.starts_with(&label_key(l))))
}

fn has_line_starting_with(reply: &str, label: &str) -> bool {
    let key = label_key(label);
    reply.lines().map(plain_line).any(|l| l.starts_with(&key))
}

fn is_flattery(reply: &str) -> bool {
    let normalized: String = reply
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' })
        .collect();
    let words: Vec<&str> = normalized.split_whitespace().collect();
    let text = format!(" {} ", words.join(" "));
    FLATTERY.iter().any(|f| text.contains(&format!(" {f} ")))
}

#[cfg(test)]
mod tests {
    use cb_prompts::dialogue::spec;

    use super::*;

    #[test]
    fn question_runs_count_once() {
        assert_eq!(count_questions("No questions."), 0);
        assert_eq!(count_questions("Why? Really?? And then\u{ff1f}"), 3);
    }

    #[test]
    fn socratic_and_clarify_allow_one_question() {
        for mode in [DialogueMode::Socratic, DialogueMode::Clarify] {
            let s = spec(mode);
            assert!(lint_reply(s, 0, s.max_words, "You say habits stick. Why do they?").is_empty());
            assert_eq!(
                lint_reply(s, 0, s.max_words, "Why? And what then?"),
                vec![Lint::TooManyQuestions { found: 2, max: 1 }]
            );
        }
        // Other modes are not linted for questions (§8.9 scopes the `?` lint to Socratic and Clarify).
        let open = spec(DialogueMode::Open);
        assert!(lint_reply(open, 0, open.max_words, "Why? And what then?").is_empty());
    }

    #[test]
    fn dialectic_needs_a_leading_label_line() {
        let s = spec(DialogueMode::Dialectic);
        assert!(lint_reply(s, 0, s.max_words, "Thesis: habits shape us.\nWhat do you mean?").is_empty());
        assert!(lint_reply(s, 1, s.max_words, "**Antithesis:** habits are chosen.").is_empty());
        assert_eq!(
            lint_reply(s, 0, s.max_words, "Habits shape us.\nThesis: maybe."),
            vec![Lint::MissingLabel]
        );
    }

    #[test]
    fn quaestio_opening_needs_every_label() {
        let s = spec(DialogueMode::Quaestio);
        let full = "Whether habits are destiny.\nObjection 1. They are chosen.\nObjection 2. They change.\n\
                    Objection 3. Willpower.\nOn the contrary: Aristotle.\nPlease write 'I answer that...'.";
        assert!(lint_reply(s, 0, s.max_words, full).is_empty());
        let partial = "Whether habits are destiny.\nObjection 1. They are chosen.\nOn the contrary: x.";
        assert_eq!(lint_reply(s, 0, s.max_words, partial), vec![Lint::MissingLabel]);
        // Later phases have no label lines to check.
        assert!(lint_reply(s, 1, s.max_words, "How would you answer objection 2?").is_empty());
    }

    #[test]
    fn feynman_probe_phase_needs_its_label() {
        let s = spec(DialogueMode::Feynman);
        assert!(lint_reply(s, 0, s.max_words, "Words I didn't follow: none.\nWhat happens next?").is_empty());
        assert_eq!(lint_reply(s, 0, s.max_words, "I got lost."), vec![Lint::MissingLabel]);
        assert!(lint_reply(s, 1, s.max_words, "So you mean habits are paths?").is_empty());
    }

    #[test]
    fn toulmin_counts_missing_map_lines() {
        let s = spec(DialogueMode::Toulmin);
        let map = "The warrant is weakest. Why does it hold?\nClaim: a\nGrounds: b\nWarrant: ?\nBacking: ?\n\
                   Qualifier: usually\nRebuttal: ?";
        assert!(lint_reply(s, 0, s.max_words, map).is_empty());
        let half = "Claim: a\nGrounds: b\nWarrant: c";
        assert_eq!(
            lint_reply(s, 0, s.max_words, half),
            vec![Lint::MissingMapLines { missing: 3 }]
        );
    }

    #[test]
    fn over_cap_and_flattery() {
        let s = spec(DialogueMode::Open);
        let long = "word ".repeat(16);
        assert!(lint_reply(s, 0, 10, &"word ".repeat(15)).is_empty());
        assert_eq!(
            lint_reply(s, 0, 10, &long),
            vec![Lint::OverCap { words: 16, cap: 10 }]
        );
        assert_eq!(
            lint_reply(s, 0, 100, "What a great question! Let us see."),
            vec![Lint::Flattery]
        );
        assert_eq!(lint_reply(s, 0, 100, "Great point, though."), vec![Lint::Flattery]);
        assert!(lint_reply(s, 0, 100, "The great questioner Socrates asked.").is_empty());
    }

    #[test]
    fn guide_texts_are_sentences_without_guide_tags() {
        for lint in [
            Lint::TooManyQuestions { found: 2, max: 1 },
            Lint::MissingLabel,
            Lint::MissingMapLines { missing: 2 },
            Lint::OverCap { words: 300, cap: 150 },
            Lint::Flattery,
        ] {
            let t = lint.guide_text();
            assert!(!t.is_empty() && !t.contains('<'), "{t}");
        }
    }
}
