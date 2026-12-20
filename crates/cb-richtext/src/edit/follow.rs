//! Following a word through the text: every paragraph that has it, in the singular or the plural.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

use super::{Editor, Position, Selection};
use crate::{BlockId, BlockKind};

/// Words that say nothing about what a text is about.
const PASSED_OVER: [&str; 40] = [
    "the", "and", "but", "for", "nor", "not", "that", "this", "these", "those", "with", "from", "into", "than", "then", "there",
    "they", "them", "their", "his", "her", "its", "our", "your", "you", "are", "was", "were", "has", "have", "had", "does", "did",
    "will", "would", "can", "could", "which", "what", "when",
];

const PLURALS: [(&str, &str); 16] = [
    ("phenomena", "phenomenon"),
    ("noumena", "noumenon"),
    ("criteria", "criterion"),
    ("analyses", "analysis"),
    ("theses", "thesis"),
    ("hypotheses", "hypothesis"),
    ("antitheses", "antithesis"),
    ("syntheses", "synthesis"),
    ("axes", "axis"),
    ("lives", "life"),
    ("selves", "self"),
    ("halves", "half"),
    ("men", "man"),
    ("women", "woman"),
    ("children", "child"),
    ("series", "series"),
];

/// A word as it is compared: in small letters and in the singular, as far as that can be told from its ending.
fn singular(word: &str) -> String {
    let word = word.to_lowercase().replace('\u{2019}', "'");
    let word = word.strip_suffix("'s").or_else(|| word.strip_suffix('\'')).unwrap_or(&word);
    if let Some((_, one)) = PLURALS.iter().find(|(many, _)| *many == word) {
        return (*one).to_owned();
    }
    if word.chars().count() < 4 || ["ss", "us", "is"].iter().any(|end| word.ends_with(end)) {
        return word.to_owned();
    }
    if let Some(stem) = word.strip_suffix("ies").filter(|s| s.chars().count() > 1) {
        return format!("{stem}y");
    }
    if ["sses", "shes", "ches", "xes", "zes"].iter().any(|end| word.ends_with(end)) {
        return word[..word.len() - 2].to_owned();
    }
    word.strip_suffix('s').unwrap_or(word).to_owned()
}

/// Where `words` (in the singular) stand one after another in `text`.
fn places(text: &str, words: &[String]) -> Vec<Range<usize>> {
    let all: Vec<(usize, &str)> = text.unicode_word_indices().collect();
    let singulars: Vec<String> = all.iter().map(|(_, w)| singular(w)).collect();
    let mut out = Vec::new();
    let mut ix = 0;
    while ix + words.len() <= all.len() {
        if singulars[ix..ix + words.len()] == *words {
            let (last, word) = all[ix + words.len() - 1];
            out.push(all[ix].0..last + word.len());
            ix += words.len();
        } else {
            ix += 1;
        }
    }
    out
}

/// The paragraphs that have a word, in the order of the text, and where in them it stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Followed {
    pub found: Vec<(BlockId, Range<usize>)>,
    /// The headings those paragraphs stand under.
    pub headings: Vec<BlockId>,
}

impl Followed {
    /// The paragraphs, each once.
    pub fn passages(&self) -> Vec<BlockId> {
        let mut out: Vec<BlockId> = self.found.iter().map(|(id, _)| *id).collect();
        out.dedup();
        out
    }
}

impl Editor {
    /// What there is to follow: the selected words, if there are a few of one paragraph, or the word at the caret.
    pub fn word_to_follow(&self) -> Option<String> {
        let sel = self.selection();
        let b = self.doc.block(sel.head.block).filter(|b| b.kind.is_textual())?;
        let text = &b.inline.text;
        let words: Vec<(usize, &str)> = text.unicode_word_indices().collect();
        let taken = if sel.is_collapsed() {
            let at = sel.head.offset;
            let (start, word) = words.iter().find(|(s, w)| *s <= at && at <= s + w.len())?;
            *start..start + word.len()
        } else if sel.anchor.block == sel.head.block {
            let (from, to) = (sel.anchor.offset.min(sel.head.offset), sel.anchor.offset.max(sel.head.offset));
            let inside: Vec<_> = words.iter().filter(|(s, w)| *s < to && from < s + w.len()).collect();
            let (first, last) = (inside.first()?, inside.last()?);
            if inside.len() > 5 {
                return None;
            }
            first.0..last.0 + last.1.len()
        } else {
            return None;
        };
        let word = &text[taken];
        let said = word.unicode_words().any(|w| w.chars().count() > 2 && !PASSED_OVER.contains(&w.to_lowercase().as_str()));
        (said && !word.contains(crate::inline::ATOM_CHAR)).then(|| word.to_owned())
    }

    /// Every paragraph with `what`, whether it stands there in the singular or the plural.
    pub fn follow(&self, what: &str) -> Followed {
        let words: Vec<String> = what.unicode_words().map(singular).collect();
        let mut out = Followed::default();
        if words.is_empty() {
            return out;
        }
        // The headings that are open here, the outermost first.
        let mut above: Vec<(u8, BlockId)> = Vec::new();
        for b in self.doc.blocks.iter().filter(|b| b.kind.is_textual()) {
            if let BlockKind::Heading(level) = b.kind {
                above.retain(|(l, _)| *l < level);
                above.push((level, b.id));
            }
            let there = places(&b.inline.text, &words);
            if there.is_empty() {
                continue;
            }
            out.found.extend(there.into_iter().map(|r| (b.id, r)));
            if b.kind.is_note() {
                continue;
            }
            for (_, heading) in &above {
                if !out.headings.contains(heading) {
                    out.headings.push(*heading);
                }
            }
        }
        out
    }

    /// The followed word at `at`, selected.
    pub fn followed_place(&self, at: &(BlockId, Range<usize>)) -> Option<Selection> {
        let (block, r) = (at.0, &at.1);
        self.doc.block(block).filter(|b| b.inline.len() >= r.end)?;
        Some(Selection { anchor: Position { block, offset: r.start }, head: Position { block, offset: r.end } })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_found_in_the_singular_and_the_plural() {
        for (a, b) in [
            ("Substances", "substance"),
            ("identities", "identity"),
            ("phenomena", "Phenomenon"),
            ("processes", "process"),
            ("causes", "cause"),
            ("Kant\u{2019}s", "Kant"),
            ("beings", "being"),
        ] {
            assert_eq!(singular(a), singular(b), "{a}");
        }
        for (a, b) in [("being", "be"), ("thesis", "these"), ("this", "thi"), ("nothingness", "nothing"), ("essence", "essential")] {
            assert_ne!(singular(a), singular(b), "{a}");
        }
    }

    #[test]
    fn it_is_followed_with_the_headings_it_stands_under() {
        let md = "# On substance\n\nNo such word here.\n\n## First\n\n### Aristotle\n\nSubstance is first. A substance[^1] lasts.\n\n## Second\n\nNothing.\n\n- of substances\n\n## Third\n\n## Free will\n\nfree will, free-will\n\n[^1]: In a note: Substance.\n";
        let mut ed = Editor::from_markdown(md);
        let f = ed.follow("substances");
        let text = |id: &BlockId| ed.doc.block(*id).map(|b| b.text().to_owned()).unwrap_or_default();
        let passages: Vec<String> = f.passages().iter().map(text).collect();
        assert_eq!(passages.len(), 4, "{passages:?}");
        assert_eq!(f.found.len(), 5);
        assert_eq!(f.headings.iter().map(text).collect::<Vec<_>>(), ["First", "Aristotle", "Second"]);
        // The heading has it too, and is a passage itself.
        assert_eq!(ed.follow("free will").found.len(), 3);
        assert!(ed.follow(" ").found.is_empty());
        // What is offered at the caret.
        let block = f.passages()[1];
        let at = |offset| Position { block, offset };
        ed.set_selection(Selection::caret(at(3)));
        assert_eq!(ed.word_to_follow().as_deref(), Some("Substance"));
        ed.set_selection(Selection::caret(at(11)));
        assert_eq!(ed.word_to_follow(), None, "is");
        ed.set_selection(Selection { anchor: at(10), head: at(18) });
        assert_eq!(ed.word_to_follow().as_deref(), Some("is first"));
    }
}
