//! What somebody wrote earlier about the same thing: the paragraphs of other essays that share the telling words of a
//! passage. Shared by the real core and the one of the tests, which only weigh the words differently.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::{md, premises, tokens};

/// Fewer words than this say nothing worth coming back to.
const SHORTEST: usize = 8;
/// As many words of a passage are looked at.
const MOST_WORDS: usize = 64;
/// With more telling words than this in the passage, two that are shared may be chance.
const LONG: usize = 24;

/// Words that say nothing about what a text is about, besides the stopwords.
const ORDINARY: &[&str] = &[
    "able", "actually", "almost", "already", "always", "another", "anyone", "anything", "around", "away", "back", "become",
    "becomes", "became", "begin", "better", "call", "called", "came", "case", "certain", "certainly", "clear", "come", "course",
    "day", "else", "enough", "everyone", "everything", "fact", "far", "find", "first", "found", "gave", "get", "give", "given",
    "getting", "giving", "go", "goes", "going", "gone", "got", "hence", "however", "indeed", "instead", "keep", "kept", "kind",
    "last", "later", "least", "leave", "left", "less", "let", "like", "little", "long", "longer", "look", "made", "making",
    "make", "many", "matter", "maybe", "mean", "meant", "merely", "much", "need", "never", "new", "next", "nothing", "often",
    "old", "one", "open", "others", "part", "people", "perhaps", "place", "point", "put", "quite",
    "rather", "really", "said", "say", "saying", "second", "see", "seem", "seemed", "seen", "simply", "since",
    "someone", "something", "sometimes", "sort", "still", "take", "taken", "taking", "talk", "tell", "thing", "think", "though",
    "three", "thus", "therefore", "together", "told", "took", "toward", "towards", "try", "turn", "two", "use", "used", "using",
    "usually", "want", "way", "well", "went", "whatever", "whether", "whole", "within", "without", "write",
    "year",
];

/// The same for "habit" and "habits", "remember" and "remembering".
fn root(stem: &str) -> String {
    let long_enough = |s: &&str| s.chars().count() >= 4;
    let cut = ["ing", "ed", "e"].iter().find_map(|end| stem.strip_suffix(end).filter(long_enough).map(|rest| (rest, *end)));
    let Some((rest, end)) = cut else { return stem.to_owned() };
    // "forgetting": the letter was doubled for the ending.
    let mut last = rest.chars().rev();
    let twice = last.next().filter(|c| last.next() == Some(*c) && !matches!(c, 'l' | 's' | 'z'));
    match twice {
        Some(c) if end != "e" => rest[..rest.len() - c.len_utf8()].to_owned(),
        _ => rest.to_owned(),
    }
}

fn every_root(text: &str) -> impl Iterator<Item = String> {
    tokens::content_words(text, "en").into_iter().map(|stem| root(&stem))
}

static ORDINARY_ROOTS: LazyLock<HashSet<String>> = LazyLock::new(|| ORDINARY.iter().flat_map(|w| every_root(w)).collect());

/// The roots of the words that say what `text` is about.
fn roots(text: &str) -> HashSet<String> {
    let tells = |r: &String| r.chars().count() >= 3 && r.chars().any(char::is_alphabetic) && !ORDINARY_ROOTS.contains(r);
    every_root(text).filter(tells).collect()
}

/// The words of a passage that say what it is about, as they stand there, each once.
#[must_use]
pub fn telling_words(passage: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let words = tokens::words(passage).into_iter().map(str::to_lowercase);
    words.filter(|w| roots(w).into_iter().any(|r| seen.insert(r))).take(MOST_WORDS).collect()
}

/// The paragraphs of an essay in which its writer says something, as plain text: no headings, quotations, notes, tables,
/// code or lists of sources, and none of a few words.
#[must_use]
pub fn own_paragraphs(essay: &str) -> Vec<String> {
    let essay = premises::numbered(essay, "");
    let (mut out, mut code, mut sources) = (Vec::new(), false, false);
    for (ix, at) in md::paragraphs(&essay).into_iter().enumerate() {
        let block = &essay[at];
        let fences = block.lines().map(str::trim_start).filter(|l| l.starts_with("```") || l.starts_with("~~~")).count();
        if code || fences > 0 {
            code ^= fences % 2 == 1;
            continue;
        }
        let first = block.trim_start();
        if (ix == 0 && first.starts_with("---")) || first.starts_with('|') || (first.starts_with("[^") && first.contains("]:")) {
            continue;
        }
        let mut own = String::new();
        for line in block.lines() {
            let heading = line.trim_start_matches('#');
            if heading.len() < line.len() && heading.starts_with(' ') {
                let name = heading.trim_matches([' ', '#']).to_lowercase();
                sources = ["bibliography", "references", "works cited", "sources"].contains(&name.as_str());
                own.push('\n');
                continue;
            }
            // What follows in the same block belongs to the quotation.
            if line.trim_start().starts_with('>') {
                break;
            }
            own.push_str(line);
            own.push('\n');
        }
        if sources {
            continue;
        }
        let plain = md::strip_markup(&without_marks_of_notes(&own));
        let long_enough = |p: &&str| p.split_whitespace().count() >= SHORTEST;
        out.extend(plain.split("\n\n").map(str::trim).filter(long_enough).map(str::to_owned));
    }
    out
}

/// A paragraph by itself does not say that these marks have their notes further down.
fn without_marks_of_notes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("[^") {
        let label = &rest[at + 2..];
        match label.find(']').filter(|end| *end > 0 && !label[..*end].contains(char::is_whitespace)) {
            Some(end) => {
                out.push_str(&rest[..at]);
                rest = &label[end + 1..];
            }
            None => {
                out.push_str(&rest[..at + 2]);
                rest = label;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A text without what may differ between two copies of it: capitals, spaces and marks.
#[must_use]
pub fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A paragraph that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found<T> {
    pub essay: T,
    pub words: String,
    /// Only to be compared with that of others for the same passage.
    pub likeness: f32,
}

/// What a passage is about: its telling words with their weights.
#[derive(Clone, Debug)]
pub struct About {
    weights: HashMap<String, f32>,
    passage: String,
}

impl About {
    /// `weighted` are the [`telling_words`] of the passage with how telling each is. One of weight 0 does not count.
    #[must_use]
    pub fn new(passage: &str, weighted: &[(String, f32)]) -> About {
        let mut weights = HashMap::new();
        for (word, weight) in weighted.iter().filter(|(_, w)| *w > 0.) {
            weights.extend(roots(word).into_iter().map(|r| (r, *weight)));
        }
        About { weights, passage: letters(passage) }
    }

    /// How much a paragraph is about the same. None when that may be chance, and for the passage itself.
    fn likeness(&self, paragraph: &str) -> Option<f32> {
        let need = if self.weights.len() > LONG { 3 } else { 2 };
        let has = roots(paragraph);
        let shared: Vec<f32> = has.iter().filter_map(|r| self.weights.get(r).copied()).collect();
        if shared.len() < need || self.passage.contains(&letters(paragraph)) {
            return None;
        }
        // A long paragraph has many words, so that it shares some of them with anything.
        Some(shared.iter().sum::<f32>() / (has.len() as f32 + 12.).sqrt())
    }

    /// The paragraphs of these essays that are about the same, the best first.
    #[must_use]
    pub fn look_in<T: Clone>(&self, essays: &[(T, String)]) -> Vec<Found<T>> {
        let mut found = Vec::new();
        for (essay, text) in essays {
            for words in own_paragraphs(text) {
                if let Some(likeness) = self.likeness(&words) {
                    found.push(Found { essay: essay.clone(), words, likeness });
                }
            }
        }
        sort(&mut found);
        found
    }
}

/// The best first.
pub fn sort<T>(found: &mut [Found<T>]) {
    found.sort_by(|a, b| b.likeness.total_cmp(&a.likeness));
}

/// The first of each essay, and at most this many.
#[must_use]
pub fn one_of_each<T: PartialEq>(found: Vec<Found<T>>, most: usize) -> Vec<Found<T>> {
    let mut out: Vec<Found<T>> = Vec::new();
    for f in found {
        if out.len() < most && !out.iter().any(|o| o.essay == f.essay) {
            out.push(f);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSAGE: &str = "A habit is a memory of the body, and forgetting it takes longer than learning it did.";

    fn about(passage: &str) -> About {
        let weighted: Vec<_> = telling_words(passage).into_iter().map(|w| (w, 1.)).collect();
        About::new(passage, &weighted)
    }

    fn found(passage: &str, essay: &str) -> Vec<String> {
        about(passage).look_in(&[((), essay.to_owned())]).into_iter().map(|f| f.words).collect()
    }

    #[test]
    fn words_meet_in_their_other_forms() {
        assert_eq!(telling_words("Habits, habit: it remembers, and remembering goes on"), ["habits", "remembers"]);
        let essay = "# On time\n\nClocks say nothing about what it is like to wait for somebody.\n\n\
            What the body does not *forget* are its habits, which no[^1] resolution reaches.\n\n[^1]: The habit of memory and body, as it is in James.\n";
        assert_eq!(found(PASSAGE, essay), ["What the body does not forget are its habits, which no resolution reaches."]);
    }

    #[test]
    fn what_is_not_the_writers_own_or_shares_only_ordinary_words_is_left_out() {
        for essay in [
            "> The body keeps its habits, and memory keeps the body, says the old book.\n\nAnd so on.",
            "> The body keeps its habits,\nand memory keeps the body, says the old book of them.",
            "## The habit of memory and the body, a heading of many words",
            "Habits of memory, and body.",
            "## Bibliography\n\nJames, William. *Habit: The Body and Its Memory*. New York: Henry Holt, 1890.",
            "```\nthe body keeps its habits\n\nand memory keeps the body, says the old book of them\n```",
            "Taking longer is what one thing does, and another thing one takes longer over.",
            "One habit does not make a person, whatever people may say about that person.",
        ] {
            assert_eq!(found(PASSAGE, essay), Vec::<String>::new(), "{essay}");
        }
        assert!(found(PASSAGE, &format!("Before.\n\n{}\n", PASSAGE.replace("memory", "*memory*"))).is_empty(), "itself");
        assert!(found("It is the way one makes the first of them.", "It is the way one makes the first of them, and the next.").is_empty());
    }

    #[test]
    fn the_best_of_each_essay() {
        let more = "The habit of the body is a memory that forgetting cannot reach.";
        let less = "The habit of getting up early is hard on the body, as everybody in the village of my childhood told us.";
        let essays = [(1, format!("{less}\n\n{more}")), (2, less.to_owned()), (3, "Nothing at all about it in the whole of this text.".into())];
        let all = about(PASSAGE).look_in(&essays);
        assert_eq!(all.len(), 3);
        let best = one_of_each(all, 3);
        assert_eq!(best.iter().map(|f| (f.essay, f.words.as_str())).collect::<Vec<_>>(), [(1, more), (2, less)]);
    }
}
