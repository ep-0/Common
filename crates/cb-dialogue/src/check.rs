//! What can be found wrong with a reply without asking a model, which could be talked round: words it puts in the
//! author's mouth, and what `lint_reply` knows.

/// Shorter quotations are terms, not quotations.
const MIN_WORDS: usize = 3;
/// A finding names at most this many words of a quotation.
const SHOWN_WORDS: usize = 12;
/// More than this says nothing new.
const MAX_QUOTES: usize = 2;
/// Fewer words than this may be a saying or a term everybody knows.
const A_SENTENCE: usize = 6;
/// A quotation is somebody's when one of these words stands before it, or after it, at most `NEAR` characters away.
const SAYING: [&str; 34] = [
    "writes", "wrote", "written", "says", "said", "saying", "puts", "states", "stated", "claims", "claimed", "argues",
    "argued", "concludes", "concluded", "asks", "asked", "answers", "answered", "adds", "added", "notes", "noted",
    "explains", "explained", "observes", "observed", "remarks", "remarked", "replies", "replied", "insists", "insisted",
    "according",
];
/// In a dialogue about a lesson these point to the book as well. Elsewhere they are as likely about a sentence that is
/// being worked on.
const OF_THE_BOOK: [&str; 13] = [
    "words", "sentence", "passage", "quote", "quotation", "phrase", "line", "put", "paragraph", "page", "chapter",
    "meditation", "dialogue",
];
/// With one of these in the sentence before it, a quotation is a proposal or an example, and nobody's words.
const OFFERED: [&str; 17] = [
    "try", "instead", "corrected", "rewrite", "rewritten", "reworded", "could", "might", "would", "suppose", "imagine",
    "consider", "someone", "somebody", "anyone", "anybody", "take",
];
const NEAR: usize = 70;

/// What is wrong with `reply`, each as one sentence for whoever writes it again. `given`: every text it may quote from,
/// what the author said and what the model was shown. `lint`: what `lint_reply` says of it.
pub(crate) fn findings(given: &[String], reply: &str, lint: Vec<String>) -> Vec<String> {
    let mut all = unknown(given, reply).iter().take(MAX_QUOTES).map(|q| named(&q.words)).collect::<Vec<_>>();
    all.extend(lint);
    all
}

/// Whole sentences that `reply` gives as somebody's own words, and that stand nowhere in `given`: nobody can vouch for
/// them. Each as one sentence for whoever writes it again. `lesson`: the words of the lesson a dialogue is about, which may
/// be quoted as the lesson's and as nobody else's.
pub(crate) fn made_up(given: &[String], lesson: Option<&str>, reply: &str) -> Vec<String> {
    somebodys(given, lesson, reply).iter().take(MAX_QUOTES).map(|q| named(&q.words)).collect()
}

/// `reply` without the marks around what is [`made_up`]: then it only says what it says.
pub(crate) fn without_marks(given: &[String], lesson: Option<&str>, reply: &str) -> String {
    let mut text = reply.to_owned();
    for q in somebodys(given, lesson, reply).iter().rev() {
        text.replace_range(q.to..q.to + q.closes.len_utf8(), "");
        let opens = text[..q.from].chars().next_back().map_or(0, char::len_utf8);
        text.replace_range(q.from - opens..q.from, "");
    }
    text
}

/// `reply` without the name the prompt has for what the dialogue is about: the reader has never seen it. `said`: all that
/// the reader said, who may speak of a seed.
pub(crate) fn without_tags(reply: &str, lesson: bool, said: &str) -> String {
    const TAG: &str = "<seed>";
    let name = if lesson { "lesson" } else { "text" };
    let mut text = String::with_capacity(reply.len() + 16);
    let mut rest = reply;
    while let Some(at) = rest.find(TAG) {
        text.push_str(&rest[..at]);
        rest = &rest[at + TAG.len()..];
        let before = text.trim_end();
        let word = before.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().to_lowercase();
        let has_article = matches!(word.as_str(), "the" | "this" | "that" | "your" | "my" | "our" | "his" | "her" | "their" | "a");
        if !has_article || before.len() == text.len() {
            text.push_str(if before.is_empty() || before.ends_with(['.', '?', '!']) { "The " } else { "the " });
        }
        text.push_str(name);
    }
    text.push_str(rest);
    // Somebody compares something to a real one.
    let real = |t: &str| ["a seed", "seeds", "acorn", "soil", "plant"].iter().any(|w| t.contains(w));
    if lesson && !said.to_lowercase().contains("seed") && !real(&text.to_lowercase()) {
        let mut out = String::with_capacity(text.len() + 16);
        let mut rest = text.as_str();
        while let Some(at) = rest.find("he seed") {
            let (before, after) = (&rest[..at], &rest[at + "he seed".len()..]);
            let whole = before.ends_with(['T', 't']) && !after.starts_with(char::is_alphanumeric);
            out.push_str(before);
            out.push_str(if whole { "he lesson" } else { "he seed" });
            rest = after;
        }
        out + rest
    } else {
        text
    }
}

/// What stands in quotation marks in `text`: of a lesson, the book's own words.
pub(crate) fn quoted_in(text: &str) -> Vec<String> {
    quotations(text).into_iter().map(|q| q.words).collect()
}

fn somebodys(given: &[String], lesson: Option<&str>, reply: &str) -> Vec<Quotation> {
    let lesson = lesson.map(plain);
    let mut all = unknown(given, reply);
    all.retain(|q| {
        let mut before = &reply[reply[..q.from].rfind('\n').map_or(0, |i| i + 1)..q.from];
        if !before.contains(char::is_alphanumeric) {
            // It has a paragraph of its own. Who says it stands at the end of the one above.
            before = reply[..q.from - before.len()].trim_end().lines().next_back().unwrap_or_default();
        }
        let before: String = before.chars().rev().take(NEAR).collect::<Vec<_>>().into_iter().rev().collect();
        let after: String = reply[q.to..].lines().next().unwrap_or_default().chars().take(NEAR / 2).collect();
        let has = |near: &str, any: &[&str]| {
            near.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| any.contains(&w))
        };
        let says = |near: &str| has(near, &SAYING) || lesson.is_some() && has(near, &OF_THE_BOOK);
        let sentence = before.trim_end_matches(|c: char| !c.is_alphanumeric()).rsplit(['.', '?', '!']).next();
        let offered = sentence.is_some_and(|s| has(s, &OFFERED));
        // A title, or a question somebody asks, is not given word for word.
        let names = is_title(&q.words) || lesson.is_none() && q.words.trim_end().ends_with('?');
        let lessons = before.to_lowercase().contains("lesson")
            && lesson.as_ref().is_some_and(|l| l.contains(&plain(&q.words)));
        q.words.split_whitespace().count() >= A_SENTENCE
            && (says(&before) || says(&after))
            && !(lessons || offered || names)
    });
    all
}

/// "What Is It Like to Be a Bat?": most words have a capital, and the others are short.
fn is_title(words: &str) -> bool {
    let words: Vec<&str> = words.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric())).collect();
    let capital = |w: &&&str| w.starts_with(char::is_uppercase);
    words.iter().filter(capital).count() * 2 >= words.len()
        && words.iter().all(|w| capital(&w) || w.chars().count() <= 4)
}

/// The quotations in `reply` that stand nowhere in `given`.
fn unknown(given: &[String], reply: &str) -> Vec<Quotation> {
    let given: Vec<String> = given.iter().map(|g| plain(g)).collect();
    let mut all = quotations(reply);
    all.retain(|q| {
        // What is left out of a quotation is marked; the parts must be there.
        q.words.split("...").map(plain).any(|part| {
            part.split(' ').count() >= MIN_WORDS && !given.iter().any(|g| g.contains(&part))
        })
    });
    all
}

fn named(q: &str) -> String {
    let mut words: Vec<&str> = q.split_whitespace().collect();
    let more = if words.len() > SHOWN_WORDS { "…" } else { "" };
    words.truncate(SHOWN_WORDS);
    format!(
        "It puts into quotation marks, as somebody's own words, what is not known to be theirs: \"{}{more}\". Leave the \
         quotation out, and do not put another in its place.",
        words.join(" ")
    )
}

/// The words in lower case, with straight apostrophes and single spaces, and nothing around any of them: a quotation may
/// have other marks in it than what it quotes.
fn plain(text: &str) -> String {
    let text = text.replace(['’', '‘'], "'").to_lowercase();
    let words = text.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()));
    words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

struct Quotation {
    /// An ellipsis is three dots here.
    words: String,
    /// Where the words begin in the reply, and where the closing mark stands.
    from: usize,
    to: usize,
    closes: char,
}

/// What stands between double quotation marks, within one paragraph each. One quotation in another belongs to it.
fn quotations(text: &str) -> Vec<Quotation> {
    let mut found = Vec::new();
    let mut start = 0;
    for whole in text.split_inclusive('\n') {
        let (at, paragraph) = (start, whole.trim_end_matches(['\n', '\r']));
        start += whole.len();
        let mut next = 0;
        while let Some(i) = paragraph[next..].find(['"', '“', '«']) {
            let opens = paragraph[next + i..].chars().next().unwrap_or('"');
            let from = next + i + opens.len_utf8();
            next = from;
            let closes = match opens {
                '“' => '”',
                '«' => '»',
                _ => '"',
            };
            let Some(long) = closing(&paragraph[from..], opens, closes) else { continue };
            let words = paragraph[from..from + long].replace('…', "...");
            next = from + long + closes.len_utf8();
            if words.split_whitespace().count() >= MIN_WORDS {
                found.push(Quotation { words, from: at + from, to: at + from + long, closes });
            }
        }
    }
    found
}

/// Where the quotation ends that `text` begins in.
fn closing(text: &str, opens: char, closes: char) -> Option<usize> {
    let mut within = 0;
    for (i, c) in text.char_indices() {
        if c == closes {
            if within == 0 {
                return Some(i);
            }
            within -= 1;
        } else if c == opens {
            within += 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said() -> Vec<String> {
        vec!["A heap is nothing over and above its grains, and that’s *all* there is.".into()]
    }

    fn found(reply: &str) -> Vec<String> {
        findings(&said(), reply, Vec::new())
    }

    #[test]
    fn words_the_author_wrote_may_be_quoted() {
        for fine in [
            "You say “nothing over and above its grains,” but a heap has a shape.",
            "\"A heap is … over and above its\nno end\" is too strong.",
            "That's \"all there is\"? Then \"A heap is nothing ... that's all there is.\" is the claim.",
            "Call it a \"mere heap\".",
            "The author's own words, 'nobody said this here', in single marks are left alone.",
            "",
        ] {
            assert_eq!(found(fine), Vec::<String>::new(), "{fine}");
        }
    }

    #[test]
    fn words_nobody_wrote_are_named() {
        let f = found("You claim that \"heaps do not exist at all\", and “every grain counts”.");
        assert!(f.len() == 2 && f[0].contains("\"heaps do not exist at all\"") && f[1].contains("\"every grain counts\""));
        assert_eq!(found("\"A heap is ... made of holes and more\"").len(), 1, "one part is invented");
        let long = format!("“{}”", "grain ".repeat(30));
        assert!(found(&long)[0].contains("grain…\"."));
        let both = findings(&said(), "“one two three four”", vec!["Ask only one question".into()]);
        assert_eq!((both.len(), both[1].as_str()), (2, "Ask only one question"));
    }

    #[test]
    fn the_reader_never_hears_of_a_seed() {
        assert_eq!(
            without_tags("In <seed> it is. The seed says so, in the seed, and the seedling grows.", true, "Why?"),
            "In the lesson it is. The lesson says so, in the lesson, and the seedling grows."
        );
        assert_eq!(without_tags("<seed> is clear; the seed grows.", false, ""), "The text is clear; the seed grows.");
        assert_eq!(
            without_tags("The <seed> claims it. <seed> says so, as your <seed> and <seed> do.", false, ""),
            "The text claims it. The text says so, as your text and the text do."
        );
        let acorn = "An acorn is not an oak: the seed needs soil.";
        assert_eq!(without_tags(acorn, true, "Why not?"), acorn);
        assert_eq!(without_tags("Is the seed a plant?", true, "A seed is a plant."), "Is the seed a plant?");
    }

    #[test]
    fn a_sentence_nobody_can_vouch_for_is_not_given_as_somebodys_words() {
        let free = |reply: &str| (made_up(&said(), None, reply).len(), without_marks(&said(), None, reply));
        let (n, text) = free("No.\nHe writes that “a heap is a habit of the eye”, and “a b c”.\nSo \"one more grain never makes a heap\", Eubulides said.");
        assert_eq!(n, 2);
        assert_eq!(
            text,
            "No.\nHe writes that a heap is a habit of the eye, and “a b c”.\nSo one more grain never makes a heap, Eubulides said."
        );
        // On a line of its own, and one quotation in another.
        assert_eq!(free("Eubulides writes:\n\n“one more grain never makes a heap”").0, 1);
        assert_eq!(
            free("He writes that “the word “heap” is true of nothing at all”.").1,
            "He writes that the word “heap” is true of nothing at all."
        );
        for fine in [
            "Try this sentence: \"A state that protects its citizens owes them nothing further.\"",
            "As you said, it drags. You could say \"a heap is what we take for one thing\".",
            "Nagel asks in \"What Is It Like to Be a Bat?\" whether physics leaves something out.",
            "He asks: \"how many grains does it take to make one?\"",
            "You wrote “a heap is ‘nothing over’ and above its grains, and that's all”.",
            "You wrote \"a heap is nothing over and above its grains\".",
            "He calls this \"the view from nowhere\".",
            "Take \"this sentence has exactly six words here\": is it true?",
        ] {
            assert_eq!(free(fine), (0, fine.to_owned()));
        }
    }

    #[test]
    fn the_lessons_words_are_not_the_books() {
        let lesson = "It belongs to intelligence to leave off in the middle. In the book's own words: “All rules can be \
                      seen from outside” (Chapter I)";
        let given = quoted_in(lesson);
        assert_eq!(given, ["All rules can be seen from outside"]);
        let wrong = |reply: &str| made_up(&given, Some(lesson), reply).len();
        assert_eq!(wrong("He writes: \"all rules can be seen from outside\"."), 0);
        assert_eq!(wrong("In his own words, \"it belongs to intelligence to leave off in the middle\"."), 1);
        assert_eq!(wrong("The lesson says \"it belongs to intelligence to leave off in the middle\"."), 0);
        assert_eq!(wrong("The lesson says that he wrote \"no machine will ever notice a thing\"."), 1);
        assert_eq!(wrong("\"no machine will ever notice a thing\" (paragraph 5)"), 1);
        assert_eq!(wrong("The corrected sentence is: \"no machine of this kind proves every truth\"."), 0);
    }
}
