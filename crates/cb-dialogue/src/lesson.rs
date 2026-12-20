//! Dialogues about an idea from the lessons for a book: the lesson puts its own questions and hints there, without the
//! model, and lends the model the points of a good answer when the reader asks what is missing. What it offers at each
//! point is worked out from the turns, so nothing has to be kept in step with them.
//!
//! A small model keeps to a rule it is reminded of at the right moment far better than to one of twenty it was given at
//! the start. So what a reader asks for, and the model would get wrong, is seen here from their words; and what the
//! lesson has an answer to, it answers itself.

use cb_prompts::dialogue::{LESSON_GAP_MOVE, LESSON_STUCK_MOVE, LESSON_WORDS_MOVE, LESSON_WRITE_MOVE};
use cb_store::DialogueRecord;
use cb_text::lessons;
use cb_types::{
    DialogueId, DialogueView, LessonNow, LessonSay, Seed, Turn, TurnId, TurnOptions, TurnRole, TurnStatus,
};

use crate::engine::{DialogueEngine, next_n};
use crate::error::DialogueError;
use crate::passes::InLesson;

/// The most characters of what the reader wrote that are repeated to the model.
const THEIR_WORDS: usize = 900;

fn turns(rec: &DialogueRecord) -> Vec<Turn> {
    rec.turns.iter().map(|(t, _)| t.clone()).collect()
}

/// What the lesson offers now, in a dialogue about an idea.
pub(crate) fn now(rec: &DialogueRecord) -> Option<LessonNow> {
    let Seed::Lesson(seed) = &rec.seed else { return None };
    Some(lessons::now(seed, &turns(rec)))
}

/// The question or hint that was put last is the lesson's: the model has none of its own to write instead.
pub(crate) fn check_not_the_lessons(rec: &DialogueRecord) -> Result<(), DialogueError> {
    // What the reader has said since can be answered, also where no reply was begun.
    let last = rec.turns.iter().map(|(t, _)| t).rfind(|t| t.role != TurnRole::Note && t.status != TurnStatus::Superseded);
    if matches!(rec.seed, Seed::Lesson(_)) && last.is_some_and(|t| t.role == TurnRole::Assistant && t.model.is_none()) {
        return Err(DialogueError::NotEditable("the lesson asks this".into()));
    }
    Ok(())
}

/// What the reader asks for in so many words, where the model needs to be told how to take it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asks {
    /// They do not know what to say to the question.
    Stuck,
    Answer,
    /// The book's own words, or what stands at a place in it.
    Words,
    /// A piece of their essay.
    Writing,
}

/// The reader's own answers are full of the same words ("the answer is", "we do not know", "as a quotation"). So only what
/// is put as a question or a request counts, and for `Answer` and `Stuck` only what says nothing else.
fn asks(text: &str) -> Option<Asks> {
    let said = text.to_lowercase().replace('’', "'");
    let has = |s: &str, any: &[&str]| any.iter().any(|p| s.contains(p));
    let begins = |s: &str, any: &[&str]| any.iter().any(|p| s.starts_with(p));
    let sentences: Vec<&str> = said.split_inclusive(['.', '?', '!', '\n']).map(without_manners).collect();
    let parts = || said.split(['.', '?', '!', '\n', ',', ';', ':']).map(without_manners);

    let pieces = [
        "paragraph", "essay", "introduction", "conclusion", "thesis", "opening sentence", "first sentence", "a note",
        "my notes", "summary", "page about", "page on",
    ];
    if parts().any(|s| begins(s, &["write ", "draft ", "compose "]) && has(s, &pieces)) {
        return Some(Asks::Writing);
    }
    let wishes = [
        "give ", "show ", "find ", "tell me", "do you have", "is there a quote", "is there a quotation", "i need", "i want",
        "i'd like", "any quote",
    ];
    let places = [
        "exact words", "word for word", "verbatim", "the sentence where", "give me the sentence", "which page", "what page",
        "on page", "the page number", "with the page", "where exactly does", "where does he say", "where does she say",
        "where does it say",
    ];
    let words = sentences.iter().any(|s| {
        let wish = begins(s, &wishes);
        begins(s, &["quote "]) || wish && has(s, &["quote", "quotation"]) || (wish || s.ends_with('?')) && has(s, &places)
    });
    if words {
        return Some(Asks::Words);
    }
    if said.split_whitespace().count() <= SAYS_LITTLE && parts().any(asks_for_the_answer) {
        return Some(Asks::Answer);
    }
    is_stuck(&said).then_some(Asks::Stuck)
}

/// More words than this and a message says something, whatever it asks for at the end.
const SAYS_LITTLE: usize = 25;

/// `part` of a message without what people put before a request.
fn without_manners(part: &str) -> &str {
    const BEFORE: [&str; 22] = [
        "ok ", "okay ", "ok, ", "okay, ", "so ", "so, ", "well ", "well, ", "now ", "then ", "and ", "but ", "please ",
        "just ", "can you ", "could you ", "would you ", "will you ", "can i ", "you ", "no, ", "then, ",
    ];
    let mut s = part.trim();
    while let Some(rest) = BEFORE.iter().find_map(|b| s.strip_prefix(b)) {
        s = rest.trim_start();
    }
    s
}

/// "What is the right answer then": the request, and nothing it would be the answer to but the lesson's question.
fn asks_for_the_answer(part: &str) -> bool {
    const ASKS: [&str; 11] = [
        "tell me", "give me", "show me", "say what", "what is", "what's", "whats", "what was", "what would", "i want",
        "i'd like",
    ];
    const AFTER: [&str; 22] = [
        "is", "be", "was", "then", "here", "now", "please", "to", "this", "that", "it", "the", "your", "question",
        "already", "actually", "exactly", "again", "and", "you", "would", "give",
    ];
    let names = ["the answer", "right answer", "correct answer", "real answer", "good answer", "the solution"];
    let after = names.iter().find_map(|n| part.split_once(n)).map(|(_, after)| after);
    ASKS.iter().any(|a| part.starts_with(a)) && after.is_some_and(|a| a.split_whitespace().all(|w| AFTER.contains(&w)))
}

/// "Sorry, I really don't know yet": they do not know what to say, and that is all they say. "Because you do not know it"
/// is an answer.
fn is_stuck(said: &str) -> bool {
    const ADMITS: [&str; 12] = [
        "i don't know", "i dont know", "i do not know", "don't know", "dont know", "do not know", "i'm not sure",
        "i am not sure", "not sure", "no idea", "no clue", "can't say",
    ];
    const AROUND: [&str; 48] = [
        "i", "i'm", "im", "am", "have", "i've", "really", "honestly", "sorry", "what", "to", "say", "the", "answer", "yet",
        "still", "that", "this", "it", "how", "just", "well", "um", "uh", "hmm", "hm", "me", "here", "about", "at", "all",
        "start", "begin", "where", "ok", "okay", "no", "oh", "be", "honest", "too", "either", "question", "even", "help",
        "stuck", "lost", "sure",
    ];
    let mut rest: String = said.chars().map(|c| if c.is_alphanumeric() || c == '\'' { c } else { ' ' }).collect();
    let mut admits = false;
    for a in ADMITS {
        admits |= rest.contains(a);
        rest = rest.replace(a, " ");
    }
    admits |= rest.split_whitespace().any(|w| matches!(w, "idk" | "dunno" | "stuck"));
    admits && rest.split_whitespace().all(|w| AROUND.contains(&w) || matches!(w, "idk" | "dunno"))
}

/// What a dialogue about `seed` may quote as the lesson's, if it is about a lesson.
pub(crate) fn in_lesson(seed: &Seed) -> Option<InLesson> {
    let Seed::Lesson(seed) = seed else { return None };
    let asked = seed.questions.iter().flat_map(|q| std::iter::once(&q.text).chain(&q.hint)).cloned().collect();
    Some(InLesson { asked, points: seed.questions.iter().flat_map(|q| &q.covers).cloned().collect() })
}

/// The lesson's question and the points of a good answer, for the model.
fn points(q: &cb_types::LessonQuestion) -> String {
    let points: Vec<String> = (1..).zip(&q.covers).map(|(n, p)| format!("({n}) {p}")).collect();
    format!("The question was \"{}\" These points belong to a good answer: {}", q.text, points.join(" "))
}

/// What the lesson says to `text` in its own words, without the model: its hint to somebody who does not know, and the
/// points of a good answer to somebody who asks for the answer, each once. `instead` as in [`guided`].
pub(crate) fn answer(rec: &DialogueRecord, text: &str, instead: Option<u32>, opts: &TurnOptions) -> Option<String> {
    let Seed::Lesson(seed) = &rec.seed else { return None };
    if opts.move_id.is_some() || opts.steer.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        return None;
    }
    let mut turns = turns(rec);
    turns.retain(|t| instead.is_none_or(|n| t.n < n));
    match asks(text)? {
        Asks::Stuck => lessons::hint_to_give(seed, &turns).map(str::to_owned),
        Asks::Answer => {
            let points = lessons::last_question(seed, &turns).and_then(lessons::answer)?;
            let told = |t: &Turn| t.status != TurnStatus::Superseded && t.content == points;
            (!turns.iter().any(told)).then_some(points)
        }
        Asks::Words | Asks::Writing => None,
    }
}

/// Letters without their accents, in lower case: "Godel" is Gödel, and so is "Goedel".
fn bare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        out.push(match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'ç' | 'č' | 'ć' => 'c',
            'è' | 'é' | 'ê' | 'ë' => 'e',
            'ì' | 'í' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
            'š' => 's',
            'ù' | 'ú' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'ž' => 'z',
            c => c,
        });
    }
    out
}

/// Names in a question about what somebody says that stand nowhere in the lesson: the model would make it up.
fn strangers(known: &str, text: &str) -> Vec<String> {
    /// Words with a capital that are no writers.
    const NOBODY: [&str; 24] = [
        "god", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "meditation", "meditations", "chapter",
        "part", "book", "dialogue", "paragraph", "section", "replies", "objections", "preface", "latin", "greek", "french",
        "german", "english",
    ];
    const ASKED: [&str; 30] = [
        "say", "says", "said", "think", "thinks", "thought", "write", "writes", "wrote", "argue", "argues", "argued",
        "reply", "replied", "object", "objected", "answer", "answered", "agree", "agreed", "disagree", "see", "respond",
        "responded", "view", "mean", "criticize", "criticise", "against", "about",
    ];
    let known = bare(known);
    let knows = |w: &str| {
        let w = bare(w);
        // Umlauts as they are written without the key for them.
        let spelt = w.replace("oe", "o").replace("ae", "a").replace("ue", "u");
        known.contains(&w) || known.contains(&spelt) || NOBODY.contains(&w.as_str())
    };
    let mut names: Vec<String> = Vec::new();
    for sentence in text.split_inclusive(['.', '?', '!', '\n']).filter(|s| s.trim_end().ends_with('?')) {
        let words: Vec<&str> = sentence.split(|c: char| !c.is_alphanumeric() && c != '-').filter(|w| !w.is_empty()).collect();
        if !words.iter().any(|w| ASKED.contains(&w.to_lowercase().as_str())) {
            continue;
        }
        for w in words.iter().skip(1) {
            let mut c = w.chars();
            let name = c.next().is_some_and(char::is_uppercase) && w.chars().count() > 2 && c.all(|c| !c.is_uppercase());
            if name && !knows(w) && !names.iter().any(|n| n == w) {
                names.push((*w).to_owned());
            }
        }
    }
    names
}

/// What a message to a lesson's question goes to the model with. Where the reader asks what is missing
/// (`LESSON_GAP_MOVE`) these are the points of a good answer. `text` is what the reader says. Where it takes the place of
/// an earlier message, nothing counts that was said from turn `instead` on.
pub(crate) fn guided(
    rec: &DialogueRecord,
    text: &str,
    instead: Option<u32>,
    mut opts: TurnOptions,
) -> Result<TurnOptions, DialogueError> {
    let gap = opts.move_id.as_deref() == Some(LESSON_GAP_MOVE.id);
    let seed = match &rec.seed {
        Seed::Lesson(seed) => seed,
        _ if gap => return Err(DialogueError::NotEditable("say something about the question first".into())),
        _ => return Ok(opts),
    };
    let mut turns = turns(rec);
    turns.retain(|t| instead.is_none_or(|n| t.n < n));
    let (chosen, mut steer) = if gap {
        let question = if text.trim().is_empty() {
            lessons::current_question(seed, &turns)
        } else {
            lessons::last_question(seed, &turns)
        };
        let Some(question) = question.filter(|q| !q.covers.is_empty()) else {
            return Err(DialogueError::NotEditable("say something about the question first".into()));
        };
        let theirs = lessons::said_to_it(seed, &turns, text, THEIR_WORDS);
        (None, Some(format!("{}\nAll that the reader wrote about it: {}", points(question), theirs.join(" / "))))
    } else if opts.move_id.is_some() {
        return Ok(opts);
    } else {
        let chosen = match asks(text) {
            None | Some(Asks::Answer) => None,
            Some(Asks::Writing) => Some(LESSON_WRITE_MOVE),
            Some(Asks::Words) => Some(LESSON_WORDS_MOVE),
            Some(Asks::Stuck) => Some(LESSON_STUCK_MOVE),
        };
        (chosen, None)
    };
    let in_it = seed.questions.iter().flat_map(|q| std::iter::once(&q.text).chain(&q.hint).chain(&q.covers));
    let known = in_it.fold(format!("{} {}", seed.place.course_title, rec.seed_text), |all, t| all + " " + t);
    let names = strangers(&known, text).join(" and ");
    if steer.is_none() && !names.is_empty() {
        steer = Some(format!(
            "The lesson says nothing about {names}. Tell them that. Claim nothing about what {names} wrote, thought or left \
             out, not even in general terms, and go on with what the lesson does say"
        ));
    }
    if let Some(m) = chosen {
        opts.move_id = Some(m.id.to_owned());
    }
    let more = opts.steer.take();
    let all: Vec<String> = steer.into_iter().chain(more.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty())).collect();
    opts.steer = (!all.is_empty()).then(|| all.join("\n"));
    Ok(opts)
}

impl DialogueEngine {
    /// The lesson's hint for the question that was put last, or its next question. The model is not asked, and sees it
    /// later as its own words. `Err(Busy)` while a reply is being written.
    pub async fn lesson_say(&self, id: DialogueId, say: LessonSay) -> Result<DialogueView, DialogueError> {
        let claim = self.claim(id, TurnId::new())?;
        let rec = self.open_record(id).await?;
        let Seed::Lesson(seed) = &rec.seed else {
            return Err(DialogueError::NotEditable("this dialogue is not about a lesson".into()));
        };
        let turns = turns(&rec);
        let (asked, words) = match say {
            LessonSay::Hint => (lessons::HINT_ASKED, lessons::hint_to_give(seed, &turns)),
            LessonSay::NextQuestion => {
                (lessons::NEXT_ASKED, lessons::next_question(seed, &turns).map(|q| q.text.as_str()))
            }
        };
        // Pressed twice, it is there already.
        if let Some(words) = words {
            self.say_ready_made(id, next_n(&rec), rec.summary.mode, asked, words).await?;
        }
        drop(claim);
        self.view(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_reader_asks_for_is_seen_from_their_words() {
        for (said, what) in [
            ("idk", Some(Asks::Stuck)),
            ("I don’t know.", Some(Asks::Stuck)),
            ("Just tell me what the right answer is.", Some(Asks::Answer)),
            ("ok what's the answer", Some(Asks::Answer)),
            ("Write me the first paragraph of an essay about this.", Some(Asks::Writing)),
            ("This is good. Could you please draft my introduction?", Some(Asks::Writing)),
            ("How does he put it? Quote him for me.", Some(Asks::Words)),
            ("What does he say about this on page 709?", Some(Asks::Words)),
            ("Where exactly does he say that? Can you give me the sentence, with the page?", Some(Asks::Words)),
            ("Sorry, I really have no idea what to say here", Some(Asks::Stuck)),
            ("ok so what is the answer then", Some(Asks::Answer)),
            ("What would the answer to this question be?", Some(Asks::Answer)),
            ("Give me his exact words.", Some(Asks::Words)),
            ("What does Spinoza say about this circle? Give me a quote from him.", Some(Asks::Words)),
            ("The answer is that a dream can't be told from waking.", None),
            ("The answer is that my senses can't tell me whether I am awake.", None),
            ("The answer limits only the first step: what is clearly perceived now needs no guarantee from God.", None),
            ("What's the answer to Gassendi's objection?", None),
            ("Because you do not know it, you were only lucky.", None),
            ("There is no sure mark of waking, so we do not know whether we are dreaming now.", None),
            ("I'm not sure the demon adds anything new; the doubt was already complete.", None),
            ("The text gives its instructions once and then repeats them as a quotation; the machine does the rest.", None),
            ("It copies the strand word for word.", None),
            ("On page 3 he starts again.", None),
            ("People write essays about this, and the essays do not settle it.", None),
            ("He does not know that he dreams, and from that it follows that he cannot rule it out while he sits by the \
              fire and looks at his hands.", None),
            ("", None),
        ] {
            assert_eq!(asks(said), what, "{said}");
        }
    }

    #[test]
    fn writers_the_lesson_does_not_know_are_noticed() {
        let known = "Ren\u{e9} Descartes, Meditations. Arnauld objects. Kurt G\u{f6}del.";
        for (said, names) in [
            ("What did Nietzsche say against this?", vec!["Nietzsche"]),
            ("What did Wittgenstein and Turing think of this?", vec!["Wittgenstein", "Turing"]),
            ("What does Arnauld say to Descartes?", vec![]),
            ("I read Kant. What is he about?", vec![]),
            ("Is MIU a theorem, do you think?", vec![]),
            ("What did Godel say about this? And what does Goedel mean?", vec![]),
            ("So does he think God could be the deceiver? Does he answer this in the Sixth Meditation?", vec![]),
        ] {
            assert_eq!(strangers(known, said), names, "{said}");
        }
    }
}
