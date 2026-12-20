//! How a dialogue begins when nobody has said anything yet, and what it is called.

use crate::DialogueMode;

/// What a dialogue is called until something is said in it.
pub const NEW_DIALOGUE: &str = "New dialogue";

impl DialogueMode {
    /// The first words of the AI in this mode when there is nothing to go on yet: no passage, no note, no earlier turn.
    /// They are shown at once, without asking the model, and the conversation goes on from them.
    #[must_use]
    pub const fn opening_line(self) -> &'static str {
        match self {
            Self::Open => "What's on your mind?",
            Self::Clarify => {
                "What are you trying to say that you haven't managed to say yet? Rough words are fine. We'll look for \
                 the exact ones."
            }
            Self::Socratic => {
                "What do you believe that you would find hard to prove? Put it in one sentence, as exactly as you can."
            }
            Self::DevilsAdvocate => {
                "Which view of yours would you least like to give up? State it as strongly as you can, and I'll take \
                 the other side."
            }
            Self::Steelman => {
                "Which view do you reject, though you suspect there is something in it? Name it and say what puts you \
                 off, and we'll build the case its best defender would make."
            }
            Self::Dialectic => {
                "Which claim are you drawn to at the moment? State it flatly, without hedging. Its opposite comes next."
            }
            Self::FiveWhys => {
                "What do you take for granted without quite knowing why? One sentence will do, and then I'll ask why."
            }
            Self::Feynman => {
                "Explain something to me that you think you understand. Assume I have never heard of it and will stop \
                 you at the first word I don't know."
            }
            Self::PreMortem => {
                "What are you planning? Imagine it is a year from now and it came to nothing. What was it, and what \
                 was it meant to do?"
            }
            Self::Analogy => {
                "Which idea would you like to see from another side? Say it plainly, and I'll look for something it \
                 is like."
            }
            Self::EssayCritic => {
                "Paste the passage you are least sure of, or give me its argument in two or three sentences. What is \
                 a reader supposed to believe at the end of it?"
            }
            Self::Toulmin => {
                "What do you want to convince someone of? Give me the claim, and the one reason it leans on most."
            }
            Self::Crux => {
                "What do you and somebody else disagree about? Give me both sides, a sentence each, yours first."
            }
            Self::Quaestio => {
                "Which question would you like to settle, one that can be answered yes or no? Say which way you lean."
            }
            Self::Interlocutor => "With whom would you like to argue, and about what?",
        }
    }
}

/// What a dialogue is called by: how it began. The first line of `message`, cut at a word.
#[must_use]
pub fn dialogue_title(message: &str) -> String {
    const MOST: usize = 60;
    let line = message.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default();
    if line.chars().count() <= MOST {
        return line.to_owned();
    }
    let cut: String = line.chars().take(MOST).collect();
    let at_word = cut.rsplit_once(char::is_whitespace).map_or(cut.as_str(), |(head, _)| head);
    format!("{}…", at_word.trim_end_matches(|ch: char| ch.is_whitespace() || ch.is_ascii_punctuation()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each is a first move and not a description of the mode, and leaves the writer exactly one thing to do.
    #[test]
    fn every_mode_has_its_own_first_words() {
        let mut seen = std::collections::HashSet::new();
        for mode in DialogueMode::ALL {
            let line = mode.opening_line();
            assert!(seen.insert(line), "{mode:?} repeats another mode");
            assert!((1..=45).contains(&line.split_whitespace().count()), "{mode:?}: {line}");
            assert!(line.matches('?').count() <= 2, "{mode:?}: {line}");
            assert!(!line.contains("mode") && !line.contains("  "), "{mode:?}: {line}");
        }
    }

    #[test]
    fn titles_come_from_the_first_line() {
        assert_eq!(dialogue_title("\n  Is time real?\nI wonder."), "Is time real?");
        let long = "Whether the ship that Theseus left behind is the same ship once every plank has been replaced";
        assert_eq!(dialogue_title(long), "Whether the ship that Theseus left behind is the same ship…");
        assert!(dialogue_title(&"x".repeat(200)).chars().count() <= 61);
        assert_eq!(dialogue_title(" \n "), "");
    }
}
